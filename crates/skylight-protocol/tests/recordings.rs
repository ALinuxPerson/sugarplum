//! Every request Big Sur's WindowServer received in the four recordings of goal 27 decodes to a typed request that
//! encodes back to the bytes it arrived as.
//!
//! The recordings are `ws-dtrace.txt` files that `harness/macos-probe/ws-mig.d` wrote (the format is documented there). They are
//! local evidence under `logs/vm/` and not committed, so the test runs only when `SUGARPLUM_HARNESS_MIG_RECORDINGS` names the
//! directory that holds the scenario folders (`logs/vm/bigsur/scenarios-20261221`); otherwise it prints why it was skipped and
//! passes. Run it with `--nocapture` to see the per-routine table.
//!
//! A request is compared in the form the relay forwards it: the header's port and voucher fields cleared, the header bits
//! reduced to the complex flag, and each out-of-line descriptor's address replaced by its offset in a blob that follows the
//! message (what `harness/macos-probe/mig-fixture.py` writes). A request the recording cut short (the dump keeps 1024 bytes
//! of a message and 4096 of an out-of-line region) is skipped and counted. A request the server itself refused (the recorded
//! reply carries the same error as our rejection) counts as refused, not as a failure.

use std::collections::{BTreeMap, BTreeSet};

use rustc_hash::FxHashMap;
use sugarplum_models::{MessageId, PortKind, SymbolicHotKey, WindowId};
use sugarplum_skylight_protocol::backing::BackingCall;
use sugarplum_skylight_protocol::connection::{ConnectionCall, HotKeyId};
use sugarplum_skylight_protocol::formats::region::{Region, Unestablished};
use sugarplum_skylight_protocol::request::{Call, decode};
use sugarplum_skylight_protocol::routine::routine_by_id;
use sugarplum_skylight_protocol::transaction::OperationList;
use sugarplum_skylight_protocol::window::WindowCall;

const SCENARIOS: [&str; 4] = [
    "goal27-mig-paired",
    "goal27-mig-paired-2",
    "goal27-mig-paired-3",
    "goal27-mig-paired-nohost",
];

/// One record of a recording: a `req`, `rep`, `ool`, `rool` or `send` line and the hex dump after it.
struct Record {
    kind: String,
    name: String,
    fields: FxHashMap<String, String>,
    data: Vec<u8>,
}

impl Record {
    fn number(&self, key: &str) -> Option<i64> {
        self.fields.get(key)?.parse().ok()
    }
}

fn parse(text: &str) -> Vec<Record> {
    let mut records: Vec<Record> = Vec::new();
    for line in text.lines() {
        if let Some((_, rest)) = line.split_once(": ").filter(|(head, _)| {
            !head.is_empty()
                && head.trim().chars().all(|c| c.is_ascii_hexdigit())
                && head.starts_with(' ')
        }) {
            // The bytes end at the first double space, where the ASCII column begins.
            let hex = rest.split("  ").next().unwrap_or("");
            if let Some(record) = records.last_mut() {
                record.data.extend(
                    hex.split(' ')
                        .filter_map(|byte| u8::from_str_radix(byte, 16).ok()),
                );
            }
            continue;
        }
        let mut parts = line.splitn(3, ' ');
        let (Some(stamp), Some(kind)) = (parts.next(), parts.next()) else {
            continue;
        };
        if stamp.parse::<u64>().is_err() || !["req", "rep", "ool", "rool", "send"].contains(&kind) {
            continue;
        }
        let rest = parts.next().unwrap_or("");
        let (name, rest) = match kind {
            "send" => ("", rest),
            _ => rest.split_once(' ').unwrap_or((rest, "")),
        };
        let fields = rest
            .split(' ')
            .filter_map(|field| field.split_once('='))
            .map(|(key, value)| (key.to_owned(), value.to_owned()))
            .collect();
        records.push(Record {
            kind: kind.to_owned(),
            name: name.strip_prefix("_X").unwrap_or(name).to_owned(),
            fields,
            data: Vec::new(),
        });
    }
    records
}

/// A request with the reply built for it and its saved out-of-line regions.
struct Exchange {
    request: Record,
    reply: Option<Record>,
    /// The reply records that did not belong to the request (the probe read a message the stub never filled).
    garbage_replies: usize,
    ool: BTreeMap<i64, Vec<u8>>,
}

/// What the recording holds that belongs to no request.
#[derive(Default)]
struct Orphans {
    /// Reply records of a stub that did not fill its reply (id 0 or 32766 and size 32766: pointers read as a header).
    garbage_replies: usize,
    /// Reply records whose request the recording lost: the thread's open request is another routine's.
    replies_of_lost_requests: usize,
}

fn exchanges(records: Vec<Record>, orphans: &mut Orphans) -> Vec<Exchange> {
    let mut result: Vec<Exchange> = Vec::new();
    let mut open: FxHashMap<String, usize> = FxHashMap::default();
    for record in records {
        let tid = record.fields.get("tid").cloned().unwrap_or_default();
        match record.kind.as_str() {
            "req" => {
                open.insert(tid, result.len());
                result.push(Exchange {
                    request: record,
                    reply: None,
                    garbage_replies: 0,
                    ool: BTreeMap::new(),
                });
            }
            "rep" => {
                if let Some(&at) = open.get(&tid) {
                    let exchange = &mut result[at];
                    if exchange.request.name == record.name {
                        // A reply has the request's id plus 100; anything else is memory the stub never filled.
                        if record.number("id") == exchange.request.number("id").map(|id| id + 100) {
                            if exchange.reply.is_none() {
                                exchange.reply = Some(record);
                            }
                        } else {
                            exchange.garbage_replies += 1;
                            orphans.garbage_replies += 1;
                        }
                    } else if record.number("size") == Some(32766) {
                        orphans.garbage_replies += 1;
                        orphans.replies_of_lost_requests += 1;
                    } else {
                        orphans.replies_of_lost_requests += 1;
                    }
                } else if record.number("size") == Some(32766) {
                    orphans.garbage_replies += 1;
                    orphans.replies_of_lost_requests += 1;
                }
            }
            "ool" => {
                if let Some(&at) = open.get(&tid) {
                    let exchange = &mut result[at];
                    if exchange.request.name == record.name {
                        exchange
                            .ool
                            .insert(record.number("index").unwrap_or(0), record.data);
                    }
                }
            }
            _ => {}
        }
    }
    result
}

/// The declared size of descriptor number `want` (the `index` of its `ool` record counts every descriptor, ports too) of a
/// recorded request, if that is an out-of-line one.
fn forwarded_size(exchange: &Exchange, want: i64) -> Option<usize> {
    let data = &exchange.request.data;
    let bits = u32::from_le_bytes(data.get(0..4)?.try_into().ok()?);
    if bits & 0x8000_0000 == 0 {
        return None;
    }
    let count = u32::from_le_bytes(data.get(24..28)?.try_into().ok()?);
    let (mut at, mut index) = (28usize, 0i64);
    for _ in 0..count {
        if *data.get(at + 11)? == 0 {
            at += 12;
            index += 1;
            continue;
        }
        if index == want {
            return Some(u32::from_le_bytes(data.get(at + 12..at + 16)?.try_into().ok()?) as usize);
        }
        at += 16;
        index += 1;
    }
    None
}

/// What a recorded request is, in the relay's forwarded form, or why it cannot be compared.
enum Forwarded {
    Whole(Vec<u8>),
    Truncated,
}

fn forwarded(exchange: &Exchange) -> Forwarded {
    let mut data = exchange.request.data.clone();
    let size = exchange.request.number("size").unwrap_or(-1);
    if size < 24 || data.len() != size as usize {
        return Forwarded::Truncated;
    }
    data[8..20].fill(0);
    let bits = u32::from_le_bytes(data[0..4].try_into().unwrap());
    data[0..4].copy_from_slice(&(bits & 0x8000_0000).to_le_bytes());
    let mut blob = Vec::new();
    if bits & 0x8000_0000 != 0 {
        let count = u32::from_le_bytes(data[24..28].try_into().unwrap());
        let (mut at, mut index) = (28usize, 0i64);
        for _ in 0..count {
            if at + 12 > data.len() {
                return Forwarded::Truncated;
            }
            if data[at + 11] == 0 {
                at += 12;
                index += 1;
                continue;
            }
            if at + 16 > data.len() {
                return Forwarded::Truncated;
            }
            let region_size =
                u32::from_le_bytes(data[at + 12..at + 16].try_into().unwrap()) as usize;
            let saved = exchange.ool.get(&index).map_or(&[][..], Vec::as_slice);
            // A region of 0 bytes has no record; a longer one is saved whole up to 4096 bytes.
            if saved.len() != region_size {
                return Forwarded::Truncated;
            }
            data[at..at + 8].copy_from_slice(&(blob.len() as u64).to_le_bytes());
            blob.extend_from_slice(saved);
            at += 16;
            index += 1;
        }
    }
    data.extend(blob);
    Forwarded::Whole(data)
}

/// The largest amounts of state one recorded client made the server hold: the evidence for the `mach::limits`
/// module of `sugarplum-windowserver-base`.
#[derive(Default)]
struct Maxima {
    properties_by_window: BTreeMap<(String, String, WindowId), BTreeSet<String>>,
    properties_by_connection: BTreeMap<(String, String), BTreeSet<(WindowId, String)>>,
    connection_properties: BTreeMap<(String, String), BTreeSet<String>>,
    regions_by_window: BTreeMap<(String, String, WindowId), BTreeSet<String>>,
    structural: BTreeMap<(String, String), BTreeSet<u64>>,
    hot_keys: BTreeMap<(String, String), BTreeSet<SymbolicHotKey>>,
    /// Every number a connection gave a hot key of its own, removed ones too.
    own_hot_keys: BTreeMap<(String, String), BTreeSet<HotKeyId>>,
    transaction_operations: usize,
    service_requests: BTreeMap<(String, u32, u32), usize>,
    max_reserve: u32,
    reserved_by_connection: BTreeMap<(String, String), u64>,
    value_bytes: usize,
    connection_value_bytes: usize,
    shape_bytes: usize,
    shadow_bytes: usize,
    corner_mask_bytes: usize,
    key_table_bytes: usize,
    title_bytes: usize,
    /// The distinct payloads registered in one scenario (the registry is server-wide).
    color_spaces: BTreeMap<String, BTreeSet<Vec<u8>>>,
    /// The pixel object's size of each window of a connection, as the recorded reply gives it.
    backings: BTreeMap<(String, String), BTreeMap<WindowId, u64>>,
}

impl Maxima {
    fn note(&mut self, scenario: &str, exchange: &Exchange, call: &Call) {
        let local = exchange
            .request
            .fields
            .get("local")
            .cloned()
            .unwrap_or_default();
        let connection = (scenario.to_owned(), local);
        let region_len = |index: i64| exchange.ool.get(&index).map_or(0, Vec::len);
        match call {
            Call::Window(WindowCall::SetProperty(r)) => {
                let window = (connection.0.clone(), connection.1.clone(), r.wid);
                self.properties_by_window
                    .entry(window)
                    .or_default()
                    .insert(r.key.clone());
                self.properties_by_connection
                    .entry(connection)
                    .or_default()
                    .insert((r.wid, r.key.clone()));
                self.value_bytes = self.value_bytes.max(region_len(0));
                if r.key == "kCGSWindowTitle"
                    && let sugarplum_skylight_protocol::window::PropertyValue::String(title) =
                        &r.value
                {
                    self.title_bytes = self.title_bytes.max(title.len());
                }
            }
            Call::Window(WindowCall::SetRegion(r)) => {
                let window = (connection.0, connection.1, r.wid);
                self.regions_by_window
                    .entry(window)
                    .or_default()
                    .insert(r.name.clone());
            }
            Call::Window(
                WindowCall::Shape(_) | WindowCall::OpaqueShape(_) | WindowCall::EventShape(_),
            ) => {
                self.shape_bytes = self.shape_bytes.max(region_len(0));
            }
            Call::Window(WindowCall::ShadowProperties(_)) => {
                self.shadow_bytes = self.shadow_bytes.max(region_len(0))
            }
            Call::Window(WindowCall::CornerMask(_)) => {
                self.corner_mask_bytes = self.corner_mask_bytes.max(region_len(0) + region_len(1));
            }
            Call::Connection(ConnectionCall::SetProperty(r)) => {
                self.connection_properties
                    .entry(connection)
                    .or_default()
                    .insert(r.key.clone());
                self.connection_value_bytes = self.connection_value_bytes.max(r.plist.len());
            }
            Call::Connection(ConnectionCall::AddRegion(r)) => {
                self.structural
                    .entry(connection)
                    .or_default()
                    .insert(r.id.0);
                self.shape_bytes = self.shape_bytes.max(region_len(0));
            }
            Call::Connection(ConnectionCall::ReserveRegions(r)) => {
                self.max_reserve = self.max_reserve.max(r.count);
                *self.reserved_by_connection.entry(connection).or_default() += u64::from(r.count);
            }
            Call::Connection(ConnectionCall::HotKey(r)) => {
                self.hot_keys
                    .entry(connection)
                    .or_default()
                    .insert(r.hot_key);
            }
            Call::Connection(ConnectionCall::ShowHide(r)) => {
                *self
                    .service_requests
                    .entry((connection.0, r.psn.high, r.psn.low))
                    .or_default() += 1;
            }
            Call::Connection(ConnectionCall::RegisterColorSpace(r)) => {
                self.color_spaces
                    .entry(connection.0)
                    .or_default()
                    .insert(r.color_space.as_ref().to_vec());
            }
            Call::Window(WindowCall::Commit(r)) => {
                // Every recorded list has only operations this crate reads, and is written back as it was.
                let list = OperationList::read(&r.list);
                assert_eq!(list.unread_opcode, None, "{:02x?}", r.list);
                assert_eq!(OperationList::write(&list.operations), r.list);
                self.transaction_operations =
                    self.transaction_operations.max(list.operations.len());
            }
            Call::Connection(ConnectionCall::SetHotKey(r)) => {
                self.own_hot_keys
                    .entry(connection)
                    .or_default()
                    .insert(r.id);
            }
            Call::Backing(BackingCall::Port(r)) => {
                let size = exchange
                    .reply
                    .as_ref()
                    .and_then(|reply| reply.data.get(48..56))
                    .map_or(0, |bytes| u64::from_le_bytes(bytes.try_into().unwrap()));
                self.backings
                    .entry(connection)
                    .or_default()
                    .insert(r.wid, size);
            }
            _ => {}
        }
    }

    fn print(&self) {
        let most = |sizes: Vec<usize>| sizes.into_iter().max().unwrap_or(0);
        eprintln!("observed maxima (per connection, or per window where named):");
        eprintln!(
            "  properties per window {}",
            most(
                self.properties_by_window
                    .values()
                    .map(BTreeSet::len)
                    .collect()
            )
        );
        eprintln!(
            "  properties per connection {}",
            most(
                self.properties_by_connection
                    .values()
                    .map(BTreeSet::len)
                    .collect()
            )
        );
        eprintln!("  property value bytes {}", self.value_bytes);
        eprintln!("  window title bytes {}", self.title_bytes);
        eprintln!(
            "  connection properties {}",
            most(
                self.connection_properties
                    .values()
                    .map(BTreeSet::len)
                    .collect()
            )
        );
        eprintln!(
            "  connection property value bytes {}",
            self.connection_value_bytes
        );
        eprintln!(
            "  named regions per window {}",
            most(self.regions_by_window.values().map(BTreeSet::len).collect())
        );
        eprintln!(
            "  structural regions per connection {}",
            most(self.structural.values().map(BTreeSet::len).collect())
        );
        eprintln!(
            "  structural ids requested in one reserve {}",
            self.max_reserve
        );
        eprintln!(
            "  structural ids reserved per connection {}",
            self.reserved_by_connection
                .values()
                .copied()
                .max()
                .unwrap_or(0)
        );
        eprintln!(
            "  hot key ids per connection {}",
            most(self.hot_keys.values().map(BTreeSet::len).collect())
        );
        eprintln!(
            "  own hot keys per connection {}, operations in one transaction {}",
            most(self.own_hot_keys.values().map(BTreeSet::len).collect()),
            self.transaction_operations
        );
        eprintln!(
            "  show/hide requests per target psn {}",
            most(self.service_requests.values().copied().collect())
        );
        eprintln!(
            "  shape bytes {} (complete records only), shadow properties bytes {}, corner mask bytes {}, key table bytes {}",
            self.shape_bytes, self.shadow_bytes, self.corner_mask_bytes, self.key_table_bytes
        );
        eprintln!(
            "  registered color spaces {}, their bytes {}",
            most(self.color_spaces.values().map(BTreeSet::len).collect()),
            most(
                self.color_spaces
                    .values()
                    .map(|set| set.iter().map(Vec::len).sum())
                    .collect()
            )
        );
        let backings = self.backings.values();
        eprintln!(
            "  backing bytes per window {}, per connection {} ({} windows)",
            backings
                .clone()
                .flat_map(BTreeMap::values)
                .max()
                .copied()
                .unwrap_or(0),
            backings
                .clone()
                .map(|windows| windows.values().sum::<u64>())
                .max()
                .unwrap_or(0),
            backings.map(BTreeMap::len).max().unwrap_or(0)
        );
    }
}

#[derive(Default)]
struct Tally {
    checked: usize,
    refused_as_recorded: usize,
    truncated: usize,
    failed: usize,
    replies_parsed: usize,
    replies_missing: usize,
    garbage_replies: usize,
}

fn differing(left: &[u8], right: &[u8]) -> String {
    let at: Vec<String> = (0..left.len().max(right.len()))
        .filter(|&i| left.get(i) != right.get(i))
        .take(8)
        .map(|i| format!("{i}:{:02x?}->{:02x?}", left.get(i), right.get(i)))
        .collect();
    format!(
        "lengths {} and {}, differing offsets {}",
        left.len(),
        right.len(),
        at.join(" ")
    )
}

#[test]
fn recorded_requests_round_trip() {
    let Some(root) = sugarplum_models::env::harness::mig_recordings() else {
        eprintln!(
            "skipped: SUGARPLUM_HARNESS_MIG_RECORDINGS is not set (it names logs/vm/bigsur/scenarios-20261221)"
        );
        return;
    };
    if !root.is_dir() {
        eprintln!("skipped: {} does not exist", root.display());
        return;
    }
    let mut tallies: BTreeMap<String, Tally> = BTreeMap::new();
    let mut untyped = 0usize;
    let mut orphans = Orphans::default();
    let mut maxima = Maxima::default();
    let (mut regions, mut regions_refused) = (0usize, 0usize);
    let mut failures: Vec<String> = Vec::new();
    let mut read = 0usize;
    for scenario in SCENARIOS {
        let path = root.join(scenario).join("ws-dtrace.txt");
        let Ok(text) = std::fs::read(&path) else {
            eprintln!("skipped scenario: {} is missing", path.display());
            continue;
        };
        read += 1;
        for exchange in exchanges(parse(&String::from_utf8_lossy(&text)), &mut orphans) {
            let id =
                MessageId(i32::try_from(exchange.request.number("id").unwrap_or(0)).unwrap_or(0));
            let name = exchange.request.name.clone();
            if name == "SetKeyTranslationTable" {
                // Its region is longer than the 4096 bytes the recording keeps: the descriptor's size says how long it was.
                let declared = exchange.request.data.get(40..44).map_or(0, |bytes| {
                    u32::from_le_bytes(bytes.try_into().unwrap()) as usize
                });
                maxima.key_table_bytes = maxima.key_table_bytes.max(declared);
            }
            // Every saved out-of-line region that starts like a region must satisfy the validity rules of `Region::decode`.
            for (index, saved) in &exchange.ool {
                let declared = forwarded_size(&exchange, *index);
                if saved.len() >= 4
                    && saved[..4] == i32::MIN.to_le_bytes()
                    && declared == Some(saved.len())
                {
                    regions += 1;
                    if Region::<Unestablished>::decode(saved).is_err() {
                        regions_refused += 1;
                        failures.push(format!("{scenario} {name}: recorded region {index} is refused by Region::decode"));
                    }
                }
            }
            if routine_by_id(id).is_none() {
                untyped += 1;
                continue;
            }
            let payload = match forwarded(&exchange) {
                Forwarded::Whole(bytes) => bytes,
                Forwarded::Truncated => {
                    // Counted for typed routines only after the decode below tells us whether this one is typed; a
                    // truncated request cannot be decoded, so count it under its routine.
                    tallies.entry(name).or_default().truncated += 1;
                    continue;
                }
            };
            let results: Vec<_> = [PortKind::Connection, PortKind::Session, PortKind::Service]
                .into_iter()
                .map(|kind| decode(kind, id, &payload))
                .collect();
            let accepted = results.iter().find_map(|result| result.as_ref().ok());
            if matches!(accepted, Some(Call::Unhandled(_))) {
                untyped += 1;
                continue;
            }
            let tally = tallies.entry(name.clone()).or_default();
            tally.garbage_replies += exchange.garbage_replies;
            let reply_code = exchange
                .reply
                .as_ref()
                .and_then(|reply| reply.number("retcode"))
                .map(|code| code as i32);
            match (&exchange.reply, accepted) {
                (Some(reply), _) => {
                    let size = reply.number("size").unwrap_or(0);
                    if size as usize == reply.data.len()
                        && sugarplum_skylight_protocol::message::Message::parse(&reply.data).is_ok()
                    {
                        tally.replies_parsed += 1;
                    }
                }
                (None, _) => tally.replies_missing += 1,
            }
            match accepted {
                Some(call) => {
                    let again = call.encode().unwrap_or_default();
                    if again == payload {
                        tally.checked += 1;
                        maxima.note(scenario, &exchange, call);
                    } else {
                        tally.failed += 1;
                        failures.push(format!(
                            "{scenario} {name}: encode differs: {}",
                            differing(&payload, &again)
                        ));
                    }
                }
                None => {
                    // Refused: fine if the recorded server refused it with the error we give.
                    let ours = results
                        .iter()
                        .filter_map(|r| r.as_ref().err())
                        .map(|r| i32::from(r.error()))
                        .collect::<Vec<_>>();
                    if reply_code.is_some_and(|code| ours.contains(&code)) {
                        tally.refused_as_recorded += 1;
                    } else {
                        tally.failed += 1;
                        failures.push(format!(
                            "{scenario} {name}: refused ({ours:?}) but the recorded reply code is {reply_code:?}: {}",
                            results.iter().filter_map(|r| r.as_ref().err()).map(ToString::to_string).collect::<Vec<_>>().join(" / ")
                        ));
                    }
                }
            }
        }
    }
    eprintln!(
        "{:<48} {:>7} {:>8} {:>9} {:>6} {:>8} {:>7}",
        "routine", "checked", "refused", "truncated", "failed", "reply ok", "no rep"
    );
    let mut total = Tally::default();
    for (name, tally) in &tallies {
        eprintln!(
            "{name:<48} {:>7} {:>8} {:>9} {:>6} {:>8} {:>7}",
            tally.checked,
            tally.refused_as_recorded,
            tally.truncated,
            tally.failed,
            tally.replies_parsed,
            tally.replies_missing
        );
        total.checked += tally.checked;
        total.refused_as_recorded += tally.refused_as_recorded;
        total.truncated += tally.truncated;
        total.failed += tally.failed;
        total.replies_parsed += tally.replies_parsed;
        total.replies_missing += tally.replies_missing;
    }
    eprintln!(
        "TOTAL typed: checked {} refused-as-recorded {} truncated {} failed {}; replies that parse {}; requests without a reply record {}; \
         requests of routines not typed {untyped}; garbage reply records (a stub that never filled its reply) {}; reply records whose request the recording lost {}; recordings read {read}",
        total.checked,
        total.refused_as_recorded,
        total.truncated,
        total.failed,
        total.replies_parsed,
        total.replies_missing,
        orphans.garbage_replies,
        orphans.replies_of_lost_requests
    );
    maxima.print();
    eprintln!(
        "recorded out-of-line regions (complete, starting with INT_MIN) checked against Region::decode: {regions}, refused {regions_refused}"
    );
    eprintln!(
        "no typed routine has a reply decoder, so replies are checked only to be well-formed messages with the id request + 100"
    );
    // Failures by routine and by the offsets that differ, with a count: the same layout fault repeats.
    let mut grouped: BTreeMap<String, (usize, String)> = BTreeMap::new();
    for failure in &failures {
        let routine = failure.split(' ').nth(1).unwrap_or("").to_owned();
        let offsets: Vec<&str> = failure
            .split("differing offsets ")
            .nth(1)
            .map(|rest| {
                rest.split(' ')
                    .map(|item| item.split(':').next().unwrap_or(""))
                    .collect()
            })
            .unwrap_or_default();
        let entry = grouped
            .entry(format!("{routine} offsets {}", offsets.join(",")))
            .or_insert((0, failure.clone()));
        entry.0 += 1;
    }
    for (key, (count, first)) in &grouped {
        eprintln!("FAIL x{count} {key}: first: {first}");
    }
    assert!(
        failures.is_empty(),
        "{} recorded requests did not round-trip",
        failures.len()
    );
}
