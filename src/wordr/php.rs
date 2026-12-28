//! The subset of PHP's `serialize` format that WordPress stores in meta and options.

use serde_json::{Map, Value};

pub fn serialize(value: &Value) -> String {
    match value {
        Value::Null => "N;".to_owned(),
        Value::Bool(flag) => format!("b:{};", u8::from(*flag)),
        Value::Number(number) => match number.as_i64() {
            Some(integer) => format!("i:{integer};"),
            None => format!("d:{number};"),
        },
        Value::String(text) => format!("s:{}:\"{text}\";", text.len()),
        Value::Array(items) => array(items.iter().enumerate().map(|(i, item)| (Value::from(i), item))),
        Value::Object(map) => array(map.iter().map(|(key, item)| {
            (
                key.parse::<i64>()
                    .map_or_else(|_| Value::from(key.as_str()), Value::from),
                item,
            )
        })),
    }
}

fn array<'a>(entries: impl ExactSizeIterator<Item = (Value, &'a Value)>) -> String {
    let length = entries.len();
    let body: String = entries
        .map(|(key, item)| serialize(&key) + serialize(item).as_str())
        .collect();

    format!("a:{length}:{{{body}}}")
}

/// Arrays become objects keyed by their PHP keys. Objects are not supported.
pub fn unserialize(text: &str) -> Option<Value> {
    parse(&mut text.as_bytes(), 0)
}

fn until<'a>(input: &mut &'a [u8], end: u8) -> Option<&'a str> {
    let at = input.iter().position(|byte| *byte == end)?;
    let (head, tail) = input.split_at(at);
    *input = &tail[1..];

    std::str::from_utf8(head).ok()
}

fn parse(input: &mut &[u8], depth: u8) -> Option<Value> {
    let kind = *input.first()?;

    if depth > 16 {
        return None;
    }
    if kind == b'N' {
        *input = input.get(2..)?;
        return Some(Value::Null);
    }

    *input = input.get(2..)?;

    match kind {
        b'b' => Some(Value::Bool(until(input, b';')? == "1")),
        b'i' => until(input, b';')?.parse::<i64>().ok().map(Value::from),
        b'd' => until(input, b';')?.parse::<f64>().ok().map(Value::from),
        b's' => {
            let length: usize = until(input, b':')?.parse().ok()?;
            let bytes = input.get(1..length.checked_add(1)?)?;
            let text = std::str::from_utf8(bytes).ok()?.to_owned();
            *input = input.get(length.checked_add(3)?..)?;

            Some(Value::String(text))
        }
        b'a' => {
            let length: usize = until(input, b':')?.parse().ok()?;
            *input = input.get(1..)?;
            let mut map = Map::new();

            for _ in 0..length {
                let key = match parse(input, depth + 1)? {
                    Value::String(key) => key,
                    key => key.to_string(),
                };
                map.insert(key, parse(input, depth + 1)?);
            }

            *input = input.get(1..)?;
            Some(Value::Object(map))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn round_trips_wordpress_metadata() {
        let value = json!({ "width": 4, "file": "2026/12/ảnh.png", "sizes": { "thumbnail": { "height": 1 } } });

        assert_eq!(unserialize(&serialize(&value)), Some(value));
        assert_eq!(serialize(&json!(["a"])), r#"a:1:{i:0;s:1:"a";}"#);
        assert_eq!(unserialize("a:1:{s:99999:\"x\";}"), None);
        assert_eq!(unserialize("s:18446744073709551615:\"x\";"), None);
    }
}
