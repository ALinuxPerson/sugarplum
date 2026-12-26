//! Binary property lists (`bplist00`), read and written by the `plist` crate.
//!
//! Apps send these in window and connection properties and as serialized color spaces, so [`Plist::read`] treats its bytes as
//! hostile. The crate checks offsets and lengths, refuses an object that contains itself and stops at 128 levels of
//! nesting, but it decodes an object again for every reference to it, so a few kilobytes can stand for more values than
//! fit in memory. [`Plist::read`] therefore works out what a plist decodes to before the crate sees it, and refuses one that is
//! too big.

use std::borrow::Cow;
use std::io::Cursor;

pub use ::plist::{Dictionary, Value};

/// What the root object may decode to, in bytes as [`SizeCheck`] counts them. Decoding allocates up to about twice this,
/// because strings and dictionaries grow as they are filled.
const DECODED_BUDGET: usize = 4 << 20;

/// How deep the `plist` crate lets arrays and dictionaries nest.
const MAX_DEPTH: usize = 128;

/// The bytes of a binary property list as they are on the wire. Several messages send an empty one for no value.
///
/// The bytes are not checked before [`read`](Self::read): the server looks at a request's other fields and at the size
/// first, and sends a list back exactly as it came, whether it can be read or not. Two are equal if their bytes are.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plist(Cow<'static, [u8]>);

impl Plist {
    /// A property list in the program's own data, which cloning does not copy.
    #[must_use]
    pub const fn from_static(bytes: &'static [u8]) -> Self {
        Self(Cow::Borrowed(bytes))
    }

    /// The property list whose root object is `value`.
    ///
    /// # Panics
    ///
    /// Never: the crate's writer fails only if the output does, which a `Vec` does not, or if a dictionary key is not a
    /// string, which a [`Dictionary`] rules out.
    #[must_use]
    pub fn write(value: &Value) -> Self {
        let mut out = Vec::new();
        value
            .to_writer_binary(&mut out)
            .expect("a value is always writable to a Vec");
        Self::from(out)
    }

    /// The root object, or `None` if the bytes are not a binary plist, or are one that would take more than about 4 MiB
    /// decoded. XML and ASCII plists are refused.
    #[must_use]
    pub fn read(&self) -> Option<Value> {
        let bytes = self.as_bytes();
        // The crate would try the other two formats.
        if !bytes.starts_with(b"bplist00") {
            return None;
        }
        SizeCheck::run(bytes)?;
        Value::from_reader(Cursor::new(bytes)).ok()
    }

    /// The bytes, as sent.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    /// How many bytes it has.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether it has no bytes, which stands for no value.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl From<Vec<u8>> for Plist {
    fn from(bytes: Vec<u8>) -> Self {
        Self(Cow::Owned(bytes))
    }
}

/// For [`ArrayRoutine::Array`](crate::session::ArrayRoutine::Array) and [`OutOfLine`](crate::body::OutOfLine), which take a
/// property list or plain bytes.
impl AsRef<[u8]> for Plist {
    fn as_ref(&self) -> &[u8] {
        self.as_bytes()
    }
}

/// A big-endian unsigned number of at most 8 bytes.
fn be(bytes: &[u8]) -> Option<usize> {
    let value = bytes
        .iter()
        .fold(0u64, |value, &byte| (value << 8) | u64::from(byte));
    usize::try_from(value).ok()
}

/// Works out what the root of a plist decodes to, without decoding it.
///
/// An object costs a [`Value`] and its content (the bytes of data or a string, the references of an array or a
/// dictionary), and a collection also costs what each of its references names, every time it is named. The cost is taken
/// from `left` as the objects are walked, and the walk stops when nothing is left. An object is walked once and its cost
/// remembered, so every step takes at least a `Value` from the budget, which bounds the walk too.
struct SizeCheck<'a> {
    /// The plist up to its trailer.
    bytes: &'a [u8],
    offsets: &'a [u8],
    offset_width: usize,
    reference_width: usize,
    left: usize,
    /// What is known of each object's cost, by index.
    costs: Vec<Cost>,
}

/// What [`SizeCheck`] knows of an object's cost.
#[derive(Clone, Copy)]
enum Cost {
    /// The object has not been reached yet.
    Unknown,
    /// Its children are being walked.
    Walking,
    /// The object and all it holds cost this much.
    Known(usize),
}

impl<'a> SizeCheck<'a> {
    /// `None` if the root costs more than [`DECODED_BUDGET`], or if the check meets something the crate refuses.
    fn run(plist: &'a [u8]) -> Option<()> {
        let (bytes, trailer) = plist.split_last_chunk::<32>()?;
        let [offset_width, reference_width] = [trailer[6], trailer[7]].map(usize::from);
        // The widths the crate reads.
        if ![offset_width, reference_width]
            .iter()
            .all(|width| matches!(width, 1..=4 | 8))
        {
            return None;
        }
        let objects = be(&trailer[8..16])?;
        let root = be(&trailer[16..24])?;
        let offsets = bytes
            .get(be(&trailer[24..32])?..)?
            .get(..objects.checked_mul(offset_width)?)?;
        let mut check = Self {
            bytes,
            offsets,
            offset_width,
            reference_width,
            left: DECODED_BUDGET,
            // `offsets` holds every object's offset, so there are no more objects than the plist has bytes.
            costs: vec![Cost::Unknown; objects],
        };
        check.walk(root, 0)
    }

    /// Charge for the object at `index`, which is inside `depth` collections, and for all it holds.
    fn walk(&mut self, index: usize, depth: usize) -> Option<()> {
        /// The content of an object whose marker has a count of items of `width` bytes: in the marker if under 15, else in
        /// an integer object after it.
        fn content(object: &[u8], width: usize) -> Option<&[u8]> {
            let (marker, rest) = object.split_first()?;
            let (count, rest) = match marker & 0xf {
                0xf => {
                    let (integer, rest) = rest.split_first()?;
                    // The crate looks only at the low two bits, so anything but an integer of 1, 2, 4 or 8 bytes is
                    // refused here.
                    if !matches!(integer, 0x10..=0x13) {
                        return None;
                    }
                    let (count, rest) = rest.split_at_checked(1 << (integer & 0x3))?;
                    (be(count)?, rest)
                }
                count => (usize::from(count), rest),
            };
            rest.get(..count.checked_mul(width)?)
        }

        let cost = self.costs.get_mut(index)?;
        match *cost {
            Cost::Known(cost) => {
                self.left = self.left.checked_sub(cost)?;
                return Some(());
            }
            // Its own children lead back to it.
            Cost::Walking => return None,
            Cost::Unknown => *cost = Cost::Walking,
        }
        let before = self.left;
        let entry = self.offsets.get(index.checked_mul(self.offset_width)?..)?;
        let object = self.bytes.get(be(entry.get(..self.offset_width)?)?..)?;
        let (content, is_collection) = match object.first()? >> 4 {
            // Booleans, integers, reals, dates and UIDs are all in the `Value`.
            0x0..=0x3 | 0x8 => (&[][..], false),
            // Data, ASCII strings and UTF-16 strings.
            0x4 | 0x5 => (content(object, 1)?, false),
            0x6 => (content(object, 2)?, false),
            // Arrays, and dictionaries with a key and a value for each entry.
            0xa => (content(object, self.reference_width)?, true),
            0xd => (content(object, 2 * self.reference_width)?, true),
            _ => return None,
        };
        self.left = self.left.checked_sub(size_of::<Value>() + content.len())?;
        if is_collection {
            if depth == MAX_DEPTH {
                return None;
            }
            for reference in content.chunks_exact(self.reference_width) {
                self.walk(be(reference)?, depth + 1)?;
            }
        }
        *self.costs.get_mut(index)? = Cost::Known(before - self.left);
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, UNIX_EPOCH};

    use ::plist::{Date, Uid};

    use super::*;
    use crate::connection::RegisterColorSpace;
    use crate::message::Message;
    use crate::routine::RequestMessage;

    /// [`Plist::read`] of bytes the tests craft or change.
    fn read(bytes: &[u8]) -> Option<Value> {
        Plist::from(bytes.to_vec()).read()
    }

    /// The bytes of [`Plist::write`].
    fn write(value: &Value) -> Vec<u8> {
        Plist::write(value).as_bytes().to_vec()
    }

    /// An object of `kind` (the high half of its marker) with a count and its content.
    fn counted(kind: u8, count: usize, content: &[u8]) -> Vec<u8> {
        let mut out = match u8::try_from(count) {
            Ok(count) if count < 15 => vec![kind | count],
            _ => [&[kind | 0xf, 0x13][..], &(count as u64).to_be_bytes()].concat(),
        };
        out.extend(content);
        out
    }

    fn references(indexes: impl IntoIterator<Item = usize>) -> Vec<u8> {
        indexes
            .into_iter()
            .flat_map(|index| u16::try_from(index).unwrap().to_be_bytes())
            .collect()
    }

    fn array(items: &[usize]) -> Vec<u8> {
        counted(0xa0, items.len(), &references(items.iter().copied()))
    }

    fn dictionary(keys: &[usize], values: &[usize]) -> Vec<u8> {
        assert_eq!(keys.len(), values.len());
        let content = references(keys.iter().chain(values).copied());
        counted(0xd0, keys.len(), &content)
    }

    fn string(text: &str) -> Vec<u8> {
        counted(0x50, text.len(), text.as_bytes())
    }

    /// The key that [`keyed`] and the crafted dictionaries give to entry `n`.
    fn key(n: usize) -> String {
        format!("k{n}")
    }

    /// The dictionary of these values under the keys `k0`, `k1` and so on.
    fn keyed(values: impl IntoIterator<Item = Value>) -> Value {
        let entries = values.into_iter().enumerate();
        Value::Dictionary(entries.map(|(n, value)| (key(n), value)).collect())
    }

    /// A plist of these encoded objects, the first of them the root, with an index for each of `indexes`: the position in
    /// `objects` of the object it names. References are two bytes.
    fn assemble_indexed(objects: &[Vec<u8>], indexes: impl IntoIterator<Item = usize>) -> Vec<u8> {
        let mut out = b"bplist00".to_vec();
        let mut offsets = Vec::new();
        for object in objects {
            offsets.push(u32::try_from(out.len()).unwrap());
            out.extend(object);
        }
        let table = out.len();
        for index in indexes {
            out.extend(offsets[index].to_be_bytes());
        }
        let count = (out.len() - table) / 4;
        out.extend([0, 0, 0, 0, 0, 0, 4, 2]);
        out.extend((count as u64).to_be_bytes());
        out.extend(0u64.to_be_bytes());
        out.extend((table as u64).to_be_bytes());
        out
    }

    /// A plist of these encoded objects, each with its own index and the first of them the root.
    fn assemble(objects: &[Vec<u8>]) -> Vec<u8> {
        assemble_indexed(objects, 0..objects.len())
    }

    /// `levels` arrays inside one another around `true`, each naming the one below `count` times.
    fn nested_arrays(levels: usize, count: usize) -> Vec<u8> {
        let mut objects: Vec<_> = (1..=levels)
            .map(|below| array(&vec![below; count]))
            .collect();
        objects.push(vec![0x09]);
        assemble(&objects)
    }

    /// The same of dictionaries, whose `count` keys are shared by all levels.
    fn nested_dictionaries(levels: usize, count: usize) -> Vec<u8> {
        let keys: Vec<_> = (levels + 1..=levels + count).collect();
        let mut objects: Vec<_> = (1..=levels)
            .map(|below| dictionary(&keys, &vec![below; count]))
            .collect();
        objects.push(vec![0x09]);
        objects.extend((0..count).map(|n| string(&key(n))));
        assemble(&objects)
    }

    /// `value` inside `levels` of the collections that `wrap` makes.
    fn wrapped(levels: usize, wrap: impl Fn(Value) -> Value) -> Value {
        (0..levels).fold(Value::Boolean(true), |value, _| wrap(value))
    }

    #[test]
    fn values_round_trip_including_long_and_non_ascii_strings() {
        let long = "a long string of more than fifteen ascii bytes";
        let date = UNIX_EPOCH + Duration::from_millis(1_600_000_000_500);
        let entries: Dictionary = [
            ("data", Value::Data(vec![0, 1, 0xff])),
            ("long data", Value::Data(vec![7; 300])),
            ("flag", Value::from(true)),
            ("off", Value::from(false)),
            ("small", Value::from(5)),
            ("medium", Value::from(257)),
            ("large", Value::from(100_000)),
            ("huge", Value::from(5_000_000_000_i64)),
            ("negative", Value::from(-7)),
            ("unsigned", Value::from(u64::MAX)),
            ("real", Value::from(0.236)),
            ("name", Value::from("tester")),
            ("long", Value::from(long)),
            (
                "unicode",
                Value::from("Tëst Üser, with more than fifteen units, one of them 🦀"),
            ),
            ("date", Value::from(Date::from(date))),
            ("uid", Value::Uid(Uid::new(70_000))),
            (
                "array",
                Value::Array(vec![Value::from(1), Value::from(long), Value::from(1)]),
            ),
            ("empty", Value::Array(Vec::new())),
            ("nested", keyed([Value::from(true)])),
        ]
        .into_iter()
        .collect();
        let value = Value::from(entries);
        assert_eq!(read(&write(&value)), Some(value));
        for root in [Value::from(long), Value::from(7.5)] {
            assert_eq!(read(&write(&root)), Some(root));
        }
        // More than 14 entries use the long form of the count; and enough objects to need two-byte references.
        let many = keyed((0..200).map(Value::from));
        assert_eq!(read(&write(&many)), Some(many));
    }

    #[test]
    fn the_offset_table_does_not_truncate_a_big_plist() {
        // More than 64 KiB of objects: offsets need three or four bytes. The strings differ, or the writer would store one.
        let big = keyed((0..400).map(|n| Value::from(format!("{n:0300}"))));
        let plist = write(&big);
        assert!(plist.len() > 0x1_0000);
        assert_eq!(read(&plist), Some(big));
    }

    #[test]
    fn shared_collections_are_read_only_within_the_budget() {
        // One object named many times is an ordinary plist.
        let three = |value: Value| vec![value; 3];
        assert_eq!(
            read(&nested_dictionaries(2, 3)),
            Some(wrapped(2, |value| keyed(three(value))))
        );
        assert_eq!(
            read(&nested_arrays(2, 3)),
            Some(wrapped(2, |value| Value::Array(three(value))))
        );
        // 100 to the power of 16 values, and 2 to the power of 128, which would never finish.
        for (levels, count) in [(16, 100), (MAX_DEPTH, 2)] {
            assert_eq!(read(&nested_dictionaries(levels, count)), None);
            assert_eq!(read(&nested_arrays(levels, count)), None);
        }
    }

    #[test]
    fn a_big_object_is_read_only_as_often_as_the_budget_allows() {
        const SIZE: usize = 0x1_0000;
        let data = counted(0x40, SIZE, &[7; SIZE]);
        let ascii = string(&"x".repeat(SIZE));
        let utf16 = counted(0x60, SIZE / 2, &[0, b'x'].repeat(SIZE / 2));
        // As the values of a dictionary: ten are read, a thousand would be 64 MB.
        let shared = |count: usize| {
            let keys: Vec<_> = (2..count + 2).collect();
            let mut objects = vec![dictionary(&keys, &vec![1; count]), data.clone()];
            objects.extend((0..count).map(|n| string(&key(n))));
            assemble(&objects)
        };
        let value = Value::Data(vec![7; SIZE]);
        assert_eq!(read(&shared(10)), Some(keyed(vec![value.clone(); 10])));
        assert_eq!(read(&shared(1000)), None);
        // In an array, up to the budget: 64 of them are 4 MiB, without the values that hold them.
        for (object, value) in [
            (&data, value),
            (&ascii, Value::from("x".repeat(SIZE))),
            (&utf16, Value::from("x".repeat(SIZE / 2))),
        ] {
            let items = |count| assemble(&[array(&vec![1; count]), object.clone()]);
            assert_eq!(read(&items(63)), Some(Value::Array(vec![value; 63])));
            assert_eq!(read(&items(64)), None);
        }
        // A repeated key leaves one entry, but it is decoded every time and so counted every time.
        let repeated =
            |count| assemble(&[dictionary(&vec![1; count], &vec![1; count]), ascii.clone()]);
        let text = "x".repeat(SIZE);
        let one: Dictionary = [(text.clone(), text)].into_iter().collect();
        assert_eq!(read(&repeated(10)), Some(Value::from(one)));
        assert_eq!(read(&repeated(1000)), None);
    }

    #[test]
    fn many_indexes_of_one_array_are_read_only_within_the_budget() {
        // The root names indexes 1 to `indexes`, all of one array, which names `true` (the last index) `items` times.
        let shared = |indexes: usize, items: usize| {
            let objects = [
                array(&(1..=indexes).collect::<Vec<_>>()),
                array(&vec![indexes + 1; items]),
                vec![0x09],
            ];
            let named = std::iter::repeat_n(1, indexes);
            assemble_indexed(&objects, [0].into_iter().chain(named).chain([2]))
        };
        let inner = Value::Array(vec![Value::from(true); 4]);
        assert_eq!(read(&shared(3, 4)), Some(Value::Array(vec![inner; 3])));
        // Reading every array once would already be 3.6 billion references.
        assert_eq!(read(&shared(60_000, 60_000)), None);
        // Arrays small enough that no single one is over the budget.
        assert_eq!(read(&shared(60_000, 100)), None);
    }

    #[test]
    fn collections_that_contain_themselves_are_refused() {
        // `{k: root}`, `[root]`, and a longer way round: `[{k: [root]}]`.
        assert_eq!(
            read(&assemble(&[dictionary(&[1], &[0]), string("k")])),
            None
        );
        assert_eq!(read(&assemble(&[array(&[0])])), None);
        let around = [
            array(&[1]),
            dictionary(&[3], &[2]),
            array(&[0]),
            string("k"),
        ];
        assert_eq!(read(&assemble(&around)), None);
    }

    #[test]
    fn nesting_stops_at_the_crates_limit() {
        assert_eq!(
            read(&nested_arrays(MAX_DEPTH, 1)),
            Some(wrapped(MAX_DEPTH, |value| Value::Array(vec![value])))
        );
        assert_eq!(
            read(&nested_dictionaries(MAX_DEPTH, 1)),
            Some(wrapped(MAX_DEPTH, |value| keyed([value])))
        );
        for levels in [MAX_DEPTH + 1, 60_000] {
            assert_eq!(read(&nested_arrays(levels, 1)), None);
            assert_eq!(read(&nested_dictionaries(levels, 1)), None);
        }
    }

    #[test]
    fn object_numbers_and_the_object_count_must_fit_the_offset_table() {
        // `[true]`: two objects. The size check itself must refuse each change, not only the crate after it.
        let plist = assemble(&[array(&[1]), vec![0x09]]);
        assert!(SizeCheck::run(&plist).is_some());
        assert!(SizeCheck::run(&assemble(&[array(&[2]), vec![0x09]])).is_none());
        // The root's number is 16 bytes from the end and the object count 24: number 2, and then a third object.
        for (back, number) in [(16, 2u64), (24, 3)] {
            let mut plist = plist.clone();
            let at = plist.len() - back;
            plist[at..at + 8].copy_from_slice(&number.to_be_bytes());
            assert!(SizeCheck::run(&plist).is_none(), "{number} at {back}");
        }
    }

    #[test]
    fn counts_must_be_integers_and_fit_the_input() {
        // Data, both kinds of string, an array and a dictionary.
        for kind in [0x40, 0x50, 0x60, 0xa0, 0xd0] {
            for count in [100, 1 << 40, 1 << 63, usize::MAX] {
                let plist = assemble(&[counted(kind, count, &[])]);
                assert_eq!(read(&plist), None, "{kind:#x} of {count}");
            }
            // An empty object whose count follows the marker, in an integer and then in what is not one.
            let empty = |integer: u8, width: usize| {
                assemble(&[[vec![kind | 0xf, integer], vec![0; width]].concat()])
            };
            for (integer, width) in [(0x10, 1), (0x11, 2), (0x12, 4), (0x13, 8)] {
                assert!(
                    read(&empty(integer, width)).is_some(),
                    "{kind:#x} {integer:#x}"
                );
            }
            for integer in [0x00, 0x14, 0x1f, 0x23, 0x24, 0x50, 0xff] {
                assert_eq!(read(&empty(integer, 16)), None, "{kind:#x} {integer:#x}");
            }
        }
    }

    #[test]
    fn the_recorded_color_spaces_and_devices_read() {
        for id in crate::connection::RECORDED_COLOR_SPACES {
            let color_space = crate::connection::recorded_color_space(id).unwrap();
            assert!(color_space.is_readable(), "color space {:#x}", id.0);
        }
        assert!(crate::session::RECORDED_DEVICES.read().is_some());
    }

    #[test]
    fn bytes_that_do_not_read_are_carried_unchanged() {
        for bytes in [&b""[..], b"nope", b"bplist00 nothing"] {
            let plist = Plist::from(bytes.to_vec());
            assert_eq!(plist.read(), None);
            let request = RegisterColorSpace {
                color_space: plist.into(),
            };
            let payload = request.encode();
            let message = Message::parse(&payload).unwrap();
            assert_eq!(message.region(0), Some(bytes));
            let decoded = RegisterColorSpace::decode(&message).unwrap();
            assert_eq!(decoded, request);
            assert_eq!(decoded.color_space.as_ref(), bytes);
        }
    }

    #[test]
    fn a_constant_equals_the_same_bytes_from_a_vec() {
        const DEVICES: Plist = crate::session::RECORDED_DEVICES;
        assert_eq!(DEVICES, Plist::from(DEVICES.as_bytes().to_vec()));
        assert_eq!(Plist::from_static(b""), Plist::default());
    }

    #[test]
    fn xml_and_ascii_plists_are_refused() {
        for text in ["<plist><true/></plist>", "{ key = value; }"] {
            assert!(Value::from_reader(Cursor::new(text)).is_ok(), "{text}");
            assert_eq!(read(text.as_bytes()), None, "{text}");
        }
    }

    #[test]
    fn hostile_plists_are_refused_without_panicking() {
        assert_eq!(read(b""), None);
        assert_eq!(read(b"nope"), None);
        assert_eq!(read(b"bplist00"), None);
        // The object count, the root's index and the table's offset, near the top of the range.
        let plist = write(&Value::from("abc"));
        for back in [24, 16, 8] {
            for number in [u64::MAX, 1 << 63, 1 << 32] {
                let mut plist = plist.clone();
                let at = plist.len() - back;
                plist[at..at + 8].copy_from_slice(&number.to_be_bytes());
                assert_eq!(read(&plist), None, "{number:#x} at {back} from the end");
            }
        }
        // Widths of the offsets and of the references that the crate does not read.
        for back in [26, 25] {
            for width in [0, 5, 9, 0xff] {
                let mut plist = plist.clone();
                let at = plist.len() - back;
                plist[at] = width;
                assert_eq!(read(&plist), None, "width {width} at {back} from the end");
            }
        }
        // Cut short anywhere.
        let devices = crate::session::RECORDED_DEVICES;
        let plist = devices.as_bytes();
        for length in 0..plist.len() {
            assert_eq!(read(&plist[..length]), None, "{length} bytes");
        }
    }
}
