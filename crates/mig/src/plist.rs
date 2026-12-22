//! Binary property lists (`bplist00`): the one reader and the one writer of this crate.
//!
//! The reader takes the top-level object of a plist of booleans, integers, reals, strings (ASCII and UTF-16), data and
//! dictionaries of those, which is what apps put in window and connection properties, what a serialized color space is and
//! what the session dictionary is.
//! It treats its input as hostile: every offset and length is checked against the bytes, the work and memory of one read
//! are bounded, and an object it does not read is `None`, never a panic or a wrong value. The writer encodes the same set, with strings of any length and non-ASCII text, and
//! offsets as wide as the file needs.

/// An object of a plist.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// A boolean.
    Bool(bool),
    /// An integer.
    Integer(i64),
    /// A real number.
    Real(f64),
    /// A string.
    String(String),
    /// Bytes.
    Data(Vec<u8>),
    /// A dictionary with string keys, in file order.
    Dictionary(Vec<(String, Value)>),
}

/// The width in bytes of a big-endian unsigned number of at most 8 bytes.
fn be(bytes: &[u8]) -> Option<usize> {
    if bytes.len() > 8 {
        return None;
    }
    let mut value = 0u64;
    for &byte in bytes {
        value = (value << 8) | u64::from(byte);
    }
    usize::try_from(value).ok()
}

/// How many bytes the smallest unsigned big-endian width that holds `value` takes: 1, 2, 4 or 8.
const fn width_of(value: usize) -> usize {
    if value <= 0xff {
        1
    } else if value <= 0xffff {
        2
    } else if value <= 0xffff_ffff {
        4
    } else {
        8
    }
}

fn integer_object(value: i64) -> Vec<u8> {
    if let Ok(byte) = u8::try_from(value) {
        vec![0x10, byte]
    } else if let Ok(word) = u16::try_from(value) {
        [&[0x11][..], &word.to_be_bytes()].concat()
    } else if let Ok(word) = u32::try_from(value) {
        [&[0x12][..], &word.to_be_bytes()].concat()
    } else {
        [&[0x13][..], &value.to_be_bytes()].concat()
    }
}

/// A marker for `kind` with a count: in the marker if under 15, else `0xf` and an integer object after it.
fn marker(kind: u8, count: usize, out: &mut Vec<u8>) {
    if count < 15 {
        out.push(kind | u8::try_from(count).unwrap_or(0));
    } else {
        out.push(kind | 0xf);
        out.extend(integer_object(i64::try_from(count).unwrap_or(i64::MAX)));
    }
}

fn string_object(text: &str) -> Vec<u8> {
    let mut out = Vec::new();
    if text.is_ascii() {
        marker(0x50, text.len(), &mut out);
        out.extend(text.as_bytes());
    } else {
        let units: Vec<u16> = text.encode_utf16().collect();
        marker(0x60, units.len(), &mut out);
        out.extend(units.iter().flat_map(|unit| unit.to_be_bytes()));
    }
    out
}

/// Add `value` and its children to `objects`, children after it, returning its index.
fn add(value: &Value, objects: &mut Vec<Vec<u8>>) -> usize {
    let index = objects.len();
    objects.push(Vec::new());
    let encoded = match value {
        Value::Bool(flag) => vec![if *flag { 0x09 } else { 0x08 }],
        Value::Integer(number) => integer_object(*number),
        Value::Real(number) => [&[0x23][..], &number.to_be_bytes()].concat(),
        Value::String(text) => string_object(text),
        Value::Data(bytes) => {
            let mut out = Vec::new();
            marker(0x40, bytes.len(), &mut out);
            out.extend(bytes);
            out
        }
        Value::Dictionary(entries) => {
            let keys: Vec<usize> = entries
                .iter()
                .map(|(key, _)| add(&Value::String(key.clone()), objects))
                .collect();
            let values: Vec<usize> = entries
                .iter()
                .map(|(_, entry)| add(entry, objects))
                .collect();
            // References are filled in once the total is known (their width depends on it): placeholders now.
            let mut out = Vec::new();
            marker(0xd0, entries.len(), &mut out);
            for reference in keys.iter().chain(&values) {
                out.extend(reference.to_be_bytes());
            }
            out
        }
    };
    objects[index] = encoded;
    index
}

/// A binary plist whose root is `value`.
#[must_use]
pub fn write(value: &Value) -> Vec<u8> {
    let mut objects = Vec::new();
    add(value, &mut objects);
    let reference_width = width_of(objects.len().saturating_sub(1));
    // Dictionaries were written with 8-byte references; narrow them now that the width is known.
    let objects: Vec<Vec<u8>> = objects
        .into_iter()
        .map(|object| {
            if object.first().is_none_or(|marker| marker >> 4 != 0xd) {
                return object;
            }
            let (count, header) = if object[0] & 0xf == 0xf {
                let width = 1usize << (object[1] & 0xf);
                (be(&object[2..2 + width]).unwrap_or(0), 2 + width)
            } else {
                (usize::from(object[0] & 0xf), 1)
            };
            let mut narrowed = object[..header].to_vec();
            for chunk in object[header..].as_chunks::<8>().0 {
                narrowed.extend(&chunk[8 - reference_width..]);
            }
            let _ = count;
            narrowed
        })
        .collect();
    let mut out = b"bplist00".to_vec();
    let mut offsets = Vec::new();
    for object in &objects {
        offsets.push(out.len());
        out.extend(object);
    }
    let table = out.len();
    let offset_width = width_of(table);
    for offset in &offsets {
        out.extend(&offset.to_be_bytes()[8 - offset_width..]);
    }
    out.extend([0; 6]);
    out.push(u8::try_from(offset_width).unwrap_or(8));
    out.push(u8::try_from(reference_width).unwrap_or(8));
    out.extend((objects.len() as u64).to_be_bytes());
    out.extend(0u64.to_be_bytes());
    out.extend((table as u64).to_be_bytes());
    out
}

/// A binary plist whose root is a dictionary with these entries, in order.
#[must_use]
pub fn write_dictionary(entries: &[(&str, Value)]) -> Vec<u8> {
    write(&Value::Dictionary(
        entries
            .iter()
            .map(|(key, value)| ((*key).to_owned(), value.clone()))
            .collect(),
    ))
}

/// How deep dictionaries may nest before the reader gives up.
const MAX_DEPTH: usize = 16;

/// What one [`read`] may spend. Each object it visits costs 1, plus the length of its content: the bytes of a string or of
/// data, the references of a dictionary. References may name one object any number of times, so the size of the input does
/// not bound what it decodes to; this does.
const READ_BUDGET: usize = 4 << 20;

struct Plist<'a> {
    bytes: &'a [u8],
    offset_width: usize,
    reference_width: usize,
    table: usize,
    objects: usize,
}

impl Plist<'_> {
    fn offset_of(&self, index: usize) -> Option<usize> {
        if index >= self.objects {
            return None;
        }
        let at = self
            .table
            .checked_add(index.checked_mul(self.offset_width)?)?;
        let offset = be(self.bytes.get(at..at.checked_add(self.offset_width)?)?)?;
        (offset < self.bytes.len()).then_some(offset)
    }

    /// The count in an object's marker or in the integer object after it, and where the content starts.
    fn count_at(&self, offset: usize) -> Option<(usize, usize)> {
        let low = usize::from(self.bytes.get(offset)? & 0xf);
        if low != 0xf {
            return Some((low, offset.checked_add(1)?));
        }
        let int = *self.bytes.get(offset.checked_add(1)?)?;
        if int >> 4 != 1 {
            return None;
        }
        let width = 1usize.checked_shl(u32::from(int & 0xf))?;
        let start = offset.checked_add(2)?;
        let end = start.checked_add(width)?;
        Some((be(self.bytes.get(start..end)?)?, end))
    }

    fn value(&self, index: usize, depth: usize, left: &mut usize) -> Option<Value> {
        /// Take `cost` from what a read has left, before it allocates or copies that much; `None` once it is spent.
        fn charge(left: &mut usize, cost: usize) -> Option<()> {
            *left = left.checked_sub(cost)?;
            Some(())
        }

        charge(left, 1)?;
        let offset = self.offset_of(index)?;
        let marker = *self.bytes.get(offset)?;
        match marker >> 4 {
            0 => match marker {
                0x08 => Some(Value::Bool(false)),
                0x09 => Some(Value::Bool(true)),
                _ => None,
            },
            1 => {
                let width = 1usize.checked_shl(u32::from(marker & 0xf))?;
                let start = offset.checked_add(1)?;
                let raw = self.bytes.get(start..start.checked_add(width)?)?;
                // An 8-byte integer is signed; shorter ones are unsigned.
                if width == 8 {
                    Some(Value::Integer(i64::from_be_bytes(raw.try_into().ok()?)))
                } else {
                    Some(Value::Integer(i64::try_from(be(raw)?).ok()?))
                }
            }
            2 => {
                let start = offset.checked_add(1)?;
                match marker & 0xf {
                    2 => Some(Value::Real(f64::from(f32::from_be_bytes(
                        self.bytes
                            .get(start..start.checked_add(4)?)?
                            .try_into()
                            .ok()?,
                    )))),
                    3 => Some(Value::Real(f64::from_be_bytes(
                        self.bytes
                            .get(start..start.checked_add(8)?)?
                            .try_into()
                            .ok()?,
                    ))),
                    _ => None,
                }
            }
            4 => {
                let (length, start) = self.count_at(offset)?;
                let data = self.bytes.get(start..start.checked_add(length)?)?;
                charge(left, data.len())?;
                Some(Value::Data(data.to_vec()))
            }
            5 => {
                let (length, start) = self.count_at(offset)?;
                let text = self.bytes.get(start..start.checked_add(length)?)?;
                charge(left, text.len())?;
                Some(Value::String(String::from_utf8(text.to_vec()).ok()?))
            }
            6 => {
                let (length, start) = self.count_at(offset)?;
                let data = self
                    .bytes
                    .get(start..start.checked_add(length.checked_mul(2)?)?)?;
                charge(left, data.len())?;
                let units: Vec<u16> = data
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|pair| u16::from_be_bytes(*pair))
                    .collect();
                Some(Value::String(String::from_utf16(&units).ok()?))
            }
            0xd if depth < MAX_DEPTH => {
                let (count, start) = self.count_at(offset)?;
                // The keys' references and the values' must all be in the input, whatever the count says.
                let references = count.checked_mul(2)?.checked_mul(self.reference_width)?;
                self.bytes.get(start..start.checked_add(references)?)?;
                charge(left, references)?;
                let reference = |at: usize| -> Option<usize> {
                    let end = at.checked_add(self.reference_width)?;
                    be(self.bytes.get(at..end)?)
                };
                let entries = (0..count)
                    .map(|entry| {
                        let key_at = start.checked_add(entry.checked_mul(self.reference_width)?)?;
                        let value_at = start.checked_add(
                            count
                                .checked_add(entry)?
                                .checked_mul(self.reference_width)?,
                        )?;
                        let Value::String(key) = self.value(reference(key_at)?, depth + 1, left)?
                        else {
                            return None;
                        };
                        Some((key, self.value(reference(value_at)?, depth + 1, left)?))
                    })
                    .collect::<Option<Vec<_>>>()?;
                Some(Value::Dictionary(entries))
            }
            _ => None,
        }
    }
}

/// The root object of a binary plist, or `None` if the bytes are not one this reader understands, or are one that would
/// take more than a few MiB to decode.
#[must_use]
pub fn read(bytes: &[u8]) -> Option<Value> {
    if !bytes.starts_with(b"bplist00") {
        return None;
    }
    let trailer = bytes.get(bytes.len().checked_sub(32)?..)?;
    let (offset_width, reference_width) = (usize::from(trailer[6]), usize::from(trailer[7]));
    if !(1..=8).contains(&offset_width) || !(1..=8).contains(&reference_width) {
        return None;
    }
    let plist = Plist {
        bytes,
        offset_width,
        reference_width,
        table: be(&trailer[24..32])?,
        objects: be(&trailer[8..16])?,
    };
    plist.value(be(&trailer[16..24])?, 0, &mut { READ_BUDGET })
}

/// The entries of a binary plist whose root is a dictionary, in order; `None` for anything else.
#[must_use]
pub fn read_dictionary(bytes: &[u8]) -> Option<Vec<(String, Value)>> {
    match read(bytes)? {
        Value::Dictionary(entries) => Some(entries),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_round_trip_including_long_and_non_ascii_strings() {
        let long = "a long string of more than fifteen ascii bytes".to_owned();
        let entries = vec![
            ("data".to_owned(), Value::Data(vec![0, 1, 0xff])),
            ("long data".to_owned(), Value::Data(vec![7; 300])),
            ("flag".to_owned(), Value::Bool(true)),
            ("off".to_owned(), Value::Bool(false)),
            ("small".to_owned(), Value::Integer(5)),
            ("medium".to_owned(), Value::Integer(257)),
            ("large".to_owned(), Value::Integer(100_000)),
            ("huge".to_owned(), Value::Integer(5_000_000_000)),
            ("negative".to_owned(), Value::Integer(-7)),
            ("real".to_owned(), Value::Real(0.236)),
            ("name".to_owned(), Value::String("tester".into())),
            ("long".to_owned(), Value::String(long.clone())),
            (
                "unicode".to_owned(),
                Value::String("Tëst Üser, with more than fifteen units".into()),
            ),
            (
                "nested".to_owned(),
                Value::Dictionary(vec![("inner".to_owned(), Value::Bool(true))]),
            ),
        ];
        let plist = write(&Value::Dictionary(entries.clone()));
        assert_eq!(read(&plist), Some(Value::Dictionary(entries)));
        assert_eq!(
            read(&write(&Value::String(long.clone()))),
            Some(Value::String(long))
        );
        assert_eq!(read(&write(&Value::Real(7.5))), Some(Value::Real(7.5)));
        // More than 14 entries use the long form of the count; and enough objects to need two-byte references.
        let many: Vec<(String, Value)> = (0..200)
            .map(|n| (format!("key{n}"), Value::Integer(n)))
            .collect();
        assert_eq!(
            read(&write(&Value::Dictionary(many.clone()))),
            Some(Value::Dictionary(many))
        );
    }

    #[test]
    fn the_offset_table_does_not_truncate_a_big_plist() {
        // More than 64 KiB of objects: offsets need three or four bytes.
        let big: Vec<(String, Value)> = (0..400)
            .map(|n| (format!("key{n}"), Value::String("x".repeat(300))))
            .collect();
        let plist = write(&Value::Dictionary(big.clone()));
        assert!(plist.len() > 0x1_0000);
        assert_eq!(read(&plist), Some(Value::Dictionary(big)));
    }

    #[test]
    fn objects_referenced_many_times_over_are_read_only_within_the_budget() {
        /// A plist of these encoded objects, the first of them the root, with one-byte references.
        fn assemble(objects: &[Vec<u8>]) -> Vec<u8> {
            let mut out = b"bplist00".to_vec();
            let mut offsets = Vec::new();
            for object in objects {
                offsets.push(u32::try_from(out.len()).unwrap());
                out.extend(object);
            }
            let table = out.len() as u64;
            out.extend(offsets.iter().flat_map(|offset| offset.to_be_bytes()));
            out.extend([0, 0, 0, 0, 0, 0, 4, 1]);
            out.extend((objects.len() as u64).to_be_bytes());
            out.extend(0u64.to_be_bytes());
            out.extend(table.to_be_bytes());
            out
        }

        /// A dictionary of `count` entries that are all the same: the key is object `key`, the value object `value`.
        fn repeated(count: usize, key: u8, value: u8) -> Vec<u8> {
            let mut out = Vec::new();
            marker(0xd0, count, &mut out);
            out.extend(std::iter::repeat_n(key, count));
            out.extend(std::iter::repeat_n(value, count));
            out
        }

        /// `levels` dictionaries inside one another, each of `count` entries that all name the one below, and every key the one
        /// string object: a few kilobytes that stand for `count` to the power of `levels` values.
        fn shared_nest(levels: u8, count: usize) -> Vec<u8> {
            let (key, leaf) = (levels, levels + 1);
            let mut objects: Vec<Vec<u8>> = (0..levels)
                .map(|level| {
                    let below = if level + 1 == levels { leaf } else { level + 1 };
                    repeated(count, key, below)
                })
                .collect();
            objects.push(string_object("k"));
            objects.push(vec![0x09]);
            assemble(&objects)
        }

        // The same shape small: one object named many times is an ordinary plist.
        let inner = Value::Dictionary(vec![("k".to_owned(), Value::Bool(true)); 3]);
        assert_eq!(
            read(&shared_nest(2, 3)),
            Some(Value::Dictionary(vec![("k".to_owned(), inner); 3]))
        );
        // As deep as the reader goes: 100 to the power of 16 values, which would never finish.
        let deepest = u8::try_from(MAX_DEPTH).unwrap();
        assert_eq!(read(&shared_nest(deepest, 100)), None);

        // One 64 KiB data object named by every entry: a few entries read, a thousand would be 64 MB.
        let mut data = Vec::new();
        marker(0x40, 0x1_0000, &mut data);
        data.resize(data.len() + 0x1_0000, 7);
        let shared = |count| assemble(&[repeated(count, 1, 2), string_object("k"), data.clone()]);
        let entry = ("k".to_owned(), Value::Data(vec![7; 0x1_0000]));
        assert_eq!(read(&shared(10)), Some(Value::Dictionary(vec![entry; 10])));
        assert_eq!(read(&shared(1000)), None);
        // The same with one long string as every key and value.
        let text = string_object(&"x".repeat(0x1_0000));
        assert_eq!(read(&assemble(&[repeated(1000, 1, 1), text])), None);
        // A count of entries the input cannot hold.
        let mut huge = Vec::new();
        marker(0xd0, 1 << 40, &mut huge);
        assert_eq!(read(&assemble(&[huge])), None);
    }

    #[test]
    fn the_recorded_color_spaces_read() {
        for id in crate::connection::RECORDED_COLOR_SPACES {
            let plist = crate::connection::recorded_color_space(id).unwrap();
            assert!(read(plist).is_some(), "color space {:#x}", id.0);
        }
    }

    #[test]
    fn hostile_plists_are_refused_without_panicking() {
        assert_eq!(read(b"nope"), None);
        assert_eq!(read(b"bplist00"), None);
        // Offsets and lengths near the top of the range.
        let mut plist = write(&Value::String("abc".into()));
        let end = plist.len();
        plist[end - 8..].copy_from_slice(&u64::MAX.to_be_bytes());
        assert_eq!(read(&plist), None);
        let mut plist = write(&Value::String("abc".into()));
        plist[8] = 0x5f;
        plist[9] = 0x13;
        plist[10..18].copy_from_slice(&[0xff; 8]);
        assert_eq!(read(&plist), None);
        let mut plist = write(&Value::String("abc".into()));
        let end = plist.len();
        plist[end - 16..end - 8].copy_from_slice(&u64::MAX.to_be_bytes());
        assert_eq!(read(&plist), None);
        // A dictionary that contains itself stops at the depth limit and is refused.
        let mut looped = write(&Value::Dictionary(vec![(
            "a".to_owned(),
            Value::Bool(true),
        )]));
        // The root is object 0 at offset 8: marker 0xd1, key reference 1, value reference 2. Point the value at the root.
        assert_eq!(looped[8..11], [0xd1, 1, 2]);
        looped[10] = 0;
        assert_eq!(read(&looped), None);
    }
}
