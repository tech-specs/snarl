// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: 2026 tech-specs
//
// SAE J1939 parameter group numbers taken from 29-bit CAN identifiers.
// Format reference: SAE J1939-21 PDU layout, as documented publicly by
// CAN in Automation and others. No SAE text is copied here.

use std::collections::BTreeMap;

use crate::can::log::{CanId, FrameKind, FrameLog};
use crate::table::Table;

/// A J1939 address and parameter group decoded from an extended CAN ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PgnInfo {
    pub pgn: u32,
    pub priority: u8,
    pub source: u8,
    /// Present for PDU1 (PF < 240). PDU2 has no destination in the ID.
    pub destination: Option<u8>,
    pub pdu_format: u8,
    pub pdu_specific: u8,
}

impl CanId {
    /// Splits a 29-bit ID into J1939 fields. Standard 11-bit IDs have none.
    pub fn j1939(self) -> Option<PgnInfo> {
        if !self.is_extended() {
            return None;
        }
        let id = self.value();
        let priority = ((id >> 26) & 0x7) as u8;
        let pf = ((id >> 16) & 0xFF) as u8;
        let ps = ((id >> 8) & 0xFF) as u8;
        let source = (id & 0xFF) as u8;
        let destination = (pf < 240).then_some(ps);
        // 18-bit PGN: EDP, DP, PF, and PS (PS is 0 for PDU1).
        let mut pgn = (id >> 8) & 0x3FFFF;
        if pf < 240 {
            pgn &= 0x3FF00;
        }
        Some(PgnInfo {
            pgn,
            priority,
            source,
            destination,
            pdu_format: pf,
            pdu_specific: ps,
        })
    }
}

/// Counts frames per PGN. Standard IDs are listed separately.
pub fn report(log: &FrameLog) -> Table {
    type RowKey = (u32, Option<u8>, u8);
    let mut rows: BTreeMap<RowKey, (usize, Option<PgnInfo>)> = BTreeMap::new();
    let mut standard = 0usize;
    for frame in &log.frames {
        if frame.kind == FrameKind::Error {
            continue;
        }
        match frame.id.j1939() {
            Some(info) => {
                let key = (info.pgn, info.destination, info.source);
                let entry = rows.entry(key).or_insert((0, Some(info)));
                entry.0 += 1;
            }
            None => standard += 1,
        }
    }
    let mut summary = vec![format!(
        "J1939: {} parameter groups from {} extended IDs",
        rows.len(),
        log.frames.len().saturating_sub(standard)
    )];
    if standard > 0 {
        summary.push(format!("{standard} standard 11-bit IDs have no PGN"));
    }
    let rows = rows
        .into_iter()
        .map(|((_, _, _), (count, info))| {
            let info = info.expect("extended rows keep PgnInfo");
            vec![
                format!("{:06X}", info.pgn),
                info.priority.to_string(),
                format!("{:02X}", info.source),
                info.destination
                    .map(|d| format!("{d:02X}"))
                    .unwrap_or_else(|| "-".to_owned()),
                count.to_string(),
            ]
        })
        .collect();
    Table {
        summary,
        columns: vec!["PGN", "Prio", "SA", "DA", "Frames"],
        rows,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pdu1_drops_the_destination_from_the_pgn() {
        // Priority 6, PF 0xEA (request, PDU1), DA 0xFF, SA 0x21.
        let id = CanId::new(0x18EAFF21, true).unwrap();
        let info = id.j1939().unwrap();
        assert_eq!(info.pgn, 0xEA00);
        assert_eq!(info.destination, Some(0xFF));
        assert_eq!(info.source, 0x21);
        assert_eq!(info.priority, 6);
    }

    #[test]
    fn pdu2_keeps_the_group_extension() {
        // EEC1: PGN 0xF004, SA 0x00, priority 3.
        let id = CanId::new(0x0CF00400, true).unwrap();
        let info = id.j1939().unwrap();
        assert_eq!(info.pgn, 0xF004);
        assert_eq!(info.destination, None);
        assert_eq!(info.source, 0);
        assert_eq!(info.priority, 3);
    }

    #[test]
    fn standard_ids_are_not_j1939() {
        assert!(CanId::new(0x123, false).unwrap().j1939().is_none());
    }

    #[test]
    fn data_page_is_part_of_the_pgn() {
        let page0 = CanId::new(0x18F00400, true).unwrap().j1939().unwrap();
        let page1 = CanId::new(0x19F00400, true).unwrap().j1939().unwrap();
        assert_eq!(page0.pgn, 0xF004);
        assert_eq!(page1.pgn, 0x1F004);
    }
}
