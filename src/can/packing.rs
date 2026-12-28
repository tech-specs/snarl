// Packing planner: which messages could share a frame, and what that saves.
//
// Every frame costs dozens of bits besides its payload, so several short
// messages from one sender take far more bus time than one full frame.

use std::collections::BTreeMap;

use super::bus::{padded_len, percent, unstuffed_bits, BitRates};
use super::dbc::{Database, Message};
use super::log::{CanId, FrameKind, FrameLog};
use crate::table::Table;

/// Fewer frames than this say little about the rate.
const MIN_FRAMES: usize = 10;
/// Messages whose time between frames varies more than this are event-driven.
const MAX_SPREAD: f64 = 0.5;

struct Candidate<'a> {
    message: &'a Message,
    frames: usize,
    fd: bool,
    /// Current bus time, without stuff bits.
    ns: i64,
    used_bits: usize,
}

pub fn plan(
    log: &FrameLog,
    database: &Database,
    rates: BitRates,
    fd: bool,
    tolerance_percent: u32,
) -> Result<Table, String> {
    let rates = rates.check()?;
    if tolerance_percent >= 100 {
        return Err("the rate tolerance must be below 100 %".to_owned());
    }
    if log.span_ns <= 0 {
        return Err("the log is too short to measure rates".to_owned());
    }
    let capacity = if fd { 64 } else { 8 };

    // Bus load is per channel, so messages can only merge within one.
    let mut total_ns: BTreeMap<u16, i64> = BTreeMap::new();
    let mut by_id: BTreeMap<(u16, CanId), Vec<usize>> = BTreeMap::new();
    for (index, frame) in log.frames.iter().enumerate() {
        if frame.kind == FrameKind::Data {
            by_id
                .entry((frame.channel, frame.id))
                .or_default()
                .push(index);
            let len = log.payload(frame).len();
            *total_ns.entry(frame.channel).or_default() +=
                frame_ns(rates, frame.id, frame.fd, frame.brs, len);
        }
    }

    let mut groups: BTreeMap<(u16, &str), Vec<Candidate>> = BTreeMap::new();
    let mut unknown = 0;
    let mut irregular = 0;
    for ((channel, id), indices) in by_id {
        let known = database
            .by_id(id)
            .and_then(|m| Some((m, m.sender.as_deref()?)));
        let Some((message, sender)) = known else {
            unknown += 1;
            continue;
        };
        if !is_periodic(log, &indices) {
            irregular += 1;
            continue;
        }
        let frames = || indices.iter().map(|i| &log.frames[*i]);
        let longest = frames().map(|f| log.payload(f).len()).max().unwrap_or(0);
        groups
            .entry((channel, sender))
            .or_default()
            .push(Candidate {
                message,
                frames: indices.len(),
                fd: frames().any(|f| f.fd),
                ns: frames()
                    .map(|f| frame_ns(rates, id, f.fd, f.brs, log.payload(f).len()))
                    .sum(),
                used_bits: message.used_bits(longest),
            });
    }

    let mut saved_ns: BTreeMap<u16, i64> = BTreeMap::new();
    let mut plans = Vec::new();
    for ((channel, sender), candidates) in groups {
        for bin in pack(candidates, capacity * 8, tolerance_percent) {
            let before: i64 = bin.iter().map(|c| c.ns).sum();
            // As often as the fastest one, so no signal gets slower.
            let frames = bin.iter().map(|c| c.frames).max().unwrap_or(0);
            let bytes = bin.iter().map(|c| c.used_bits).sum::<usize>().div_ceil(8);
            // Keep the highest priority among them, which is the lowest ID.
            let id = bin.iter().map(|c| c.message.id).min_by_key(priority);
            let (Some(id), Ok(count)) = (id, i64::try_from(frames)) else {
                continue;
            };
            let after = count * frame_ns(rates, id, fd, fd, padded_len(bytes));
            if bin.len() < 2 || after >= before {
                continue;
            }
            *saved_ns.entry(channel).or_default() += before - after;
            let names: Vec<&str> = bin.iter().map(|c| c.message.name.as_str()).collect();
            let row = vec![
                log.channels[usize::from(channel)].clone(),
                sender.to_owned(),
                format!("{:.1}", frames as f64 * 1e9 / log.span_ns as f64),
                bytes.to_string(),
                format!("{:.2}", percent(before, log.span_ns)),
                format!("{:.2}", percent(after, log.span_ns)),
                names.join(" + "),
            ];
            plans.push((before - after, row));
        }
    }
    plans.sort_by_key(|(saved, _)| std::cmp::Reverse(*saved));

    let mut summary = Vec::new();
    for (channel, total) in total_ns {
        let saved = saved_ns.get(&channel).copied().unwrap_or(0);
        summary.push(format!(
            "{}: {:.1} % now, about {:.1} % after merging",
            log.channels[usize::from(channel)],
            percent(total, log.span_ns),
            percent(total - saved, log.span_ns),
        ));
    }
    summary.push("Estimate without stuff bits. Merging changes the sender's firmware, the DBC file and every receiver.".to_owned());
    if fd {
        summary.push("CAN FD frames need every device on the bus to support CAN FD.".to_owned());
    }
    if irregular > 0 {
        summary.push(format!("{irregular} IDs left out: not periodic"));
    }
    if unknown > 0 {
        summary.push(format!("{unknown} IDs left out: no sender in the DBC file"));
    }
    Ok(Table {
        summary,
        columns: vec![
            "Channel",
            "Sender",
            "Per second",
            "Bytes",
            "Load % now",
            "Load % after",
            "Merge",
        ],
        rows: plans.into_iter().map(|(_, row)| row).collect(),
    })
}

fn frame_ns(rates: BitRates, id: CanId, fd: bool, brs: bool, len: usize) -> i64 {
    let mut bits = unstuffed_bits(id.is_extended(), fd, len);
    if !brs {
        bits.nominal += std::mem::take(&mut bits.data);
    }
    rates.duration_ns(bits)
}

/// Arbitration order: the first 11 bits decide, then standard beats extended.
fn priority(id: &CanId) -> (u32, bool, u32) {
    if id.is_extended() {
        (id.value() >> 18, true, id.value() & 0x3_FFFF)
    } else {
        (id.value(), false, 0)
    }
}

/// Whether the time between frames is steady, ignoring a few outliers.
fn is_periodic(log: &FrameLog, indices: &[usize]) -> bool {
    if indices.len() < MIN_FRAMES {
        return false;
    }
    let mut gaps: Vec<i64> = indices
        .windows(2)
        .map(|pair| log.frames[pair[1]].time_ns - log.frames[pair[0]].time_ns)
        .collect();
    gaps.sort_unstable();
    let at = |fraction: f64| gaps[((gaps.len() - 1) as f64 * fraction) as usize];
    let median = at(0.5);
    median > 0 && (at(0.9) - at(0.1)) as f64 <= MAX_SPREAD * median as f64
}

/// Groups messages of similar rate and fills frames, largest message first.
fn pack(
    mut candidates: Vec<Candidate>,
    capacity_bits: usize,
    tolerance_percent: u32,
) -> Vec<Vec<Candidate>> {
    // A CAN FD message does not fit a plan for classic frames.
    candidates.retain(|c| c.used_bits > 0 && (capacity_bits > 64 || !c.fd));
    candidates.sort_by_key(|c| std::cmp::Reverse(c.frames));
    let mut bins: Vec<Vec<Candidate>> = Vec::new();
    while let Some(fastest) = candidates.first().map(|c| c.frames) {
        let slowest = fastest as f64 * (1.0 - f64::from(tolerance_percent) / 100.0);
        let split = candidates.partition_point(|c| c.frames as f64 >= slowest);
        let rest = candidates.split_off(split);
        let mut similar = std::mem::replace(&mut candidates, rest);
        similar.sort_by_key(|c| std::cmp::Reverse(c.used_bits));
        let first_bin = bins.len();
        for candidate in similar {
            let fits = |bin: &&mut Vec<Candidate>| {
                bin.iter().map(|c| c.used_bits).sum::<usize>() + candidate.used_bits
                    <= capacity_bits
            };
            match bins[first_bin..].iter_mut().find(fits) {
                Some(bin) => bin.push(candidate),
                None => bins.push(vec![candidate]),
            }
        }
    }
    bins
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::can::log;

    /// Eight one-byte messages from A at 100 Hz, one from B, one event.
    fn sample() -> (FrameLog, Database) {
        let mut dbc = String::from("VERSION \"\"\n\nNS_ :\n\nBS_:\n\nBU_: A B\n\n");
        for (id, sender) in (0x100..0x108)
            .map(|id| (id, "A"))
            .chain([(0x200, "B"), (0x300, "A")])
        {
            dbc += &format!(
                "BO_ {id} M{id:X}: 1 {sender}\n SG_ S{id:X} : 0|8@1+ (1,0) [0|0] \"\" A\n\n"
            );
        }
        let mut text = String::new();
        for i in 0..200 {
            for id in (0x100..0x108).chain([0x200]) {
                text += &format!("({}.{:02}0) can0 {id:03X}#01\n", i / 100, i % 100);
            }
            if i % 7 == 0 || i % 11 == 0 {
                text += &format!("({}.{:02}5) can0 300#01\n", i / 100, i % 100);
            }
        }
        (
            log::parse(text.as_bytes()).unwrap(),
            Database::parse(dbc.as_bytes()).unwrap(),
        )
    }

    #[test]
    fn merges_small_messages_of_one_sender() {
        let (log, database) = sample();
        let table = plan(&log, &database, BitRates::default(), false, 20).unwrap();
        assert_eq!(table.rows.len(), 1);
        let row = &table.rows[0];
        assert_eq!(row[1], "A");
        assert_eq!(row[6].matches('+').count(), 7);
        assert_eq!(row[3], "8");
        // 8 frames of 55 bits become one of 111 bits.
        let (before, after): (f64, f64) = (row[4].parse().unwrap(), row[5].parse().unwrap());
        assert!((after / before - 111.0 / 440.0).abs() < 0.002, "{row:?}");
        assert!(table
            .summary
            .iter()
            .any(|s| s.starts_with("1 IDs left out: not periodic")));
    }

    #[test]
    fn different_rates_stay_apart() {
        let mut text = String::new();
        for i in 0..100 {
            text += &format!("({}.{:02}) can0 100#01\n", i / 100, i % 100);
            if i % 5 == 0 {
                text += &format!("({}.{:02}) can0 101#01\n", i / 100, i % 100);
            }
        }
        let (_, database) = sample();
        let log = log::parse(text.as_bytes()).unwrap();
        let rows = |tolerance| {
            plan(&log, &database, BitRates::default(), false, tolerance)
                .unwrap()
                .rows
                .len()
        };
        assert_eq!(rows(20), 0);
        // Sent five times as often, the slow message costs more than it saves.
        assert_eq!(rows(99), 1);
    }

    #[test]
    fn fd_without_rate_switch_takes_longer() {
        let id = CanId::new(0x100, false).unwrap();
        let ns = |brs| frame_ns(BitRates::default(), id, true, brs, 8);
        // 30 nominal and 96 data bits at 500 and 2000 kbit/s.
        assert_eq!(ns(true), 30 * 2000 + 96 * 500);
        assert_eq!(ns(false), 126 * 2000);
    }

    #[test]
    fn priority_follows_arbitration() {
        let id = |value, extended| CanId::new(value, extended).unwrap();
        // The extended ID starts with 0x100 but loses to the standard one.
        assert!(priority(&id(0x100, false)) < priority(&id(0x100 << 18, true)));
        assert!(priority(&id(0x100 << 18, true)) < priority(&id(0x101, false)));
    }

    #[test]
    fn bad_settings_are_errors() {
        let (log, database) = sample();
        assert!(plan(&log, &database, BitRates::default(), false, 100).is_err());
        let single = log::parse(b"(1.0) can0 100#01").unwrap();
        assert!(plan(&single, &database, BitRates::default(), true, 20).is_err());
    }
}
