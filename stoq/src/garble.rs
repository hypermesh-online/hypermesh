// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Damages what this node sends, for the gate: a peer that has everything a real one has, but for
//! some of its messages. Only with the feature `garble`, which no released program is built with, and
//! only if `HYPERMESH_GARBLE` has a number, from which the damage follows.

use std::sync::{Mutex, OnceLock, PoisonError};

use rand::rngs::StdRng;
use rand::seq::SliceRandom;
use rand::{Rng, SeedableRng};
use serde_json::{json, Value};

/// Of so many messages one is damaged. With more of the first kind, no link would come about.
const HANDSHAKES: u32 = 12;
const MESSAGES: u32 = 3;

/// `message`, or what is left of it.
pub(crate) fn message(message: &[u8]) -> Vec<u8> {
    one_in(MESSAGES, message)
}

/// The same for a message before two nodes know each other.
pub(crate) fn handshake(message: &[u8]) -> Vec<u8> {
    one_in(HANDSHAKES, message)
}

fn one_in(of: u32, message: &[u8]) -> Vec<u8> {
    static RANDOM: OnceLock<Option<Mutex<StdRng>>> = OnceLock::new();
    let random = RANDOM.get_or_init(|| {
        let seed = std::env::var("HYPERMESH_GARBLE").ok()?.parse().ok()?;
        Some(Mutex::new(StdRng::seed_from_u64(seed)))
    });
    let Some(random) = random else {
        return message.to_vec();
    };
    let mut random = random.lock().unwrap_or_else(PoisonError::into_inner);
    if !random.gen_ratio(1, of) {
        return message.to_vec();
    }
    let (what, damaged) = damage(message, &mut *random);
    let kind = message.first().copied().unwrap_or_default();
    tracing::info!("garbled 0x{kind:02x}, {} bytes: {what}", message.len());
    damaged
}

/// `message` with one thing wrong, and what that is. JSON stays JSON, or nothing would come past the
/// parser: it may have a head of a few bytes, whose length is mostly put right.
pub fn damage(message: &[u8], random: &mut impl Rng) -> (String, Vec<u8>) {
    for head in [0, 1, 5] {
        let Some(body) = message.get(head..) else {
            break;
        };
        let is_json = matches!(body.first(), Some(b'{' | b'['));
        let Some(mut value) = is_json.then(|| serde_json::from_slice(body).ok()).flatten() else {
            continue;
        };
        if random.gen_ratio(1, 8) {
            break;
        }
        let what = damage_json(&mut value, random);
        let body = value.to_string().into_bytes();
        let mut damaged = message[..head].to_vec();
        if head == 5 && random.gen_ratio(7, 8) {
            damaged[1..].copy_from_slice(&(body.len() as u32).to_le_bytes());
        }
        damaged.extend(body);
        return (what, damaged);
    }
    damage_bytes(message, random)
}

fn damage_bytes(message: &[u8], random: &mut impl Rng) -> (String, Vec<u8>) {
    let mut damaged = message.to_vec();
    let length = damaged.len();
    // Lengths and kinds are near the beginning.
    let at = random
        .gen_range(0..=length)
        .min(random.gen_range(0..=length));
    let upto = (at + random.gen_range(1..=64)).min(length);
    let what = match random.gen_range(0..6) {
        0 => {
            damaged.truncate(at);
            "ends"
        }
        1 => {
            damaged.splice(at..at, [0; 300].map(|_: u8| random.gen()));
            "more of it"
        }
        2 => {
            let twice = damaged[at..upto].to_vec();
            damaged.splice(at..at, twice);
            "a piece twice"
        }
        3 => {
            damaged.drain(at..upto);
            "a piece missing"
        }
        4 => {
            let bit = 1 << random.gen_range(0..8);
            damaged[at..upto].iter_mut().take(1).for_each(|b| *b ^= bit);
            "another bit"
        }
        _ => {
            let extreme = [0x00, 0x01, 0x7f, 0x80, 0xff];
            let extreme = extreme[random.gen_range(0..extreme.len())];
            let wide = [1, 2, 4, 8][random.gen_range(0..4)];
            damaged[at..upto]
                .iter_mut()
                .take(wide)
                .for_each(|b| *b = extreme);
            "another number"
        }
    };
    (format!("{what} at {at}"), damaged)
}

/// One value of `value`, at any depth, becomes another. Returns where, and what it is now.
pub fn damage_json(value: &mut Value, random: &mut impl Rng) -> String {
    let deeper = !random.gen_ratio(1, 6);
    match value {
        Value::Object(fields) if deeper && !fields.is_empty() => {
            let names: Vec<String> = fields.keys().cloned().collect();
            let name = &names[random.gen_range(0..names.len())];
            if random.gen_ratio(1, 12) {
                fields.remove(name);
                return format!("/{name} is gone");
            }
            let below = fields.get_mut(name).map(|v| damage_json(v, random));
            format!("/{name}{}", below.unwrap_or_default())
        }
        Value::Array(all) if deeper && !all.is_empty() => {
            let at = random.gen_range(0..all.len());
            format!("/{at}{}", damage_json(&mut all[at], random))
        }
        Value::String(text) if deeper && text.starts_with(['{', '[']) => {
            // A record inside a record.
            let mut inside = serde_json::from_str(text).unwrap_or_default();
            let what = damage_json(&mut inside, random);
            *text = inside.to_string();
            format!(":{what}")
        }
        _ => {
            *value = other(value, random);
            let now: String = value.to_string().chars().take(40).collect();
            format!(" is now {now}")
        }
    }
}

/// Something else of the kind of `value`, or not even that.
fn other(value: &Value, random: &mut impl Rng) -> Value {
    let any = [
        json!(null),
        json!(""),
        json!(-1),
        json!([]),
        json!({}),
        json!(true),
    ];
    let fitting = match value {
        Value::Null => vec![json!("x"), json!(0), json!([0]), json!({"x": 0})],
        Value::Bool(is) => vec![json!(!is)],
        Value::Number(_) => {
            let whole = [
                0,
                1,
                255,
                256,
                u32::MAX.into(),
                1 << 53,
                i64::MAX as u64,
                u64::MAX,
            ];
            let mut all: Vec<Value> = whole.map(Value::from).into();
            all.extend([
                json!(-1),
                json!(i64::MIN),
                json!(0.5),
                json!(1e308),
                json!(-1e308),
            ]);
            all
        }
        Value::String(text) => {
            let shorter: String = text.chars().skip(1).collect();
            let longer = [text.as_str(), "é"].concat();
            // `é` takes two bytes, here at places where somebody might cut.
            let odd = [
                "",
                "é",
                "0123456é89abcdéfghij0123456é",
                "../../../x",
                "/",
                "\0",
                "a\nb",
                "*",
            ];
            let mut all: Vec<Value> = odd.map(Value::from).into();
            all.extend([shorter, longer, text.repeat(2), "f".repeat(64)].map(Value::from));
            all.push(Value::from("x".repeat(100_000)));
            all
        }
        Value::Array(all) => {
            let mut mixed = all.clone();
            mixed.shuffle(random);
            let mut short = all.clone();
            short.pop();
            vec![
                json!([]),
                Value::from([&all[..], all].concat()),
                mixed.into(),
                short.into(),
                json!([all]),
            ]
        }
        Value::Object(_) => vec![json!({}), json!([value])],
    };
    let from = if random.gen_ratio(1, 5) {
        &any[..]
    } else {
        &fitting[..]
    };
    from[random.gen_range(0..from.len())].clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_damaged_message_is_another_one_and_mostly_still_json() {
        let mut random = StdRng::seed_from_u64(1);
        let body =
            json!({"sender": "é", "entries": [{"at": 1, "is": true, "of": null}], "none": {}});
        let sent = [b"\x55\0\0\0\0", body.to_string().as_bytes()].concat();
        let is_json = |damaged: &[u8]| {
            let body = damaged.get(5..).unwrap_or_default();
            serde_json::from_slice::<Value>(body).is_ok()
        };
        let damaged: Vec<_> = (0..500).map(|_| damage(&sent, &mut random).1).collect();
        assert!(damaged.iter().filter(|one| **one != sent).count() > 450);
        assert!(damaged.iter().filter(|one| is_json(one)).count() > 350);
        assert_eq!(damage(b"", &mut random).1.len() % 300, 0);
    }
}
