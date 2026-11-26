use std::collections::HashMap;

use super::{PNG_MAGIC, PUA_END, PUA_START};

const MAX_CMAP_GROUPS: usize = 65_536;
const MAX_SBIX_STRIKES: usize = 64;

pub(super) fn is_png(bytes: &[u8]) -> bool {
    bytes.len() >= PNG_MAGIC.len() && bytes.starts_with(PNG_MAGIC)
}

fn read_u16(data: &[u8], off: usize) -> Option<u16> {
    let end = off.checked_add(2)?;
    let b: [u8; 2] = data.get(off..end)?.try_into().ok()?;
    Some(u16::from_be_bytes(b))
}

fn read_u32(data: &[u8], off: usize) -> Option<u32> {
    let end = off.checked_add(4)?;
    let b: [u8; 4] = data.get(off..end)?.try_into().ok()?;
    Some(u32::from_be_bytes(b))
}

fn slice_table(data: &[u8], off: usize, len: usize) -> Option<&[u8]> {
    let end = off.checked_add(len)?;
    data.get(off..end)
}

struct Tables<'a> {
    maxp: &'a [u8],
    cmap: &'a [u8],
    sbix: &'a [u8],
}

fn locate_tables(data: &[u8]) -> Option<Tables<'_>> {
    if data.len() < 12 {
        return None;
    }
    let sfnt = read_u32(data, 0)?;
    if !matches!(sfnt, 0x0001_0000 | 0x7472_7565 | 0x4F54_544F) {
        return None;
    }
    let num_tables = usize::from(read_u16(data, 4)?);
    let dir_end = 12usize.checked_add(num_tables.checked_mul(16)?)?;
    if dir_end > data.len() {
        return None;
    }
    let mut maxp = None;
    let mut cmap = None;
    let mut sbix = None;
    for i in 0..num_tables {
        let rec = 12 + i * 16;
        let tag = data.get(rec..rec + 4)?;
        let off = usize::try_from(read_u32(data, rec + 8)?).ok()?;
        let len = usize::try_from(read_u32(data, rec + 12)?).ok()?;
        match tag {
            b"maxp" => maxp = slice_table(data, off, len),
            b"cmap" => cmap = slice_table(data, off, len),
            b"sbix" => sbix = slice_table(data, off, len),
            _ => {}
        }
    }
    Some(Tables {
        maxp: maxp?,
        cmap: cmap?,
        sbix: sbix?,
    })
}

fn parse_cmap_pua(cmap: &[u8], num_glyphs: usize) -> HashMap<u32, usize> {
    let mut out = HashMap::new();
    let Some(num_sub) = read_u16(cmap, 2).map(usize::from) else {
        return out;
    };
    let Some(records_end) = 4usize.checked_add(num_sub.saturating_mul(8)) else {
        return out;
    };
    if records_end > cmap.len() {
        return out;
    }
    for i in 0..num_sub {
        let rec = 4 + i * 8;
        let Some(sub_off) = read_u32(cmap, rec + 4).and_then(|v| usize::try_from(v).ok()) else {
            continue;
        };
        if read_u16(cmap, sub_off) != Some(12) {
            continue;
        }
        let Some(num_groups) = read_u32(cmap, sub_off + 12).and_then(|v| usize::try_from(v).ok())
        else {
            continue;
        };
        if num_groups == 0 || num_groups > MAX_CMAP_GROUPS {
            continue;
        }
        let Some(groups_start) = sub_off.checked_add(16) else {
            continue;
        };
        let Some(groups_bytes) = num_groups.checked_mul(12) else {
            continue;
        };
        let Some(groups_end) = groups_start.checked_add(groups_bytes) else {
            continue;
        };
        if groups_end > cmap.len() {
            continue;
        }
        for g in 0..num_groups {
            let off = groups_start + g * 12;
            let (Some(start_cp), Some(end_cp), Some(start_gid)) = (
                read_u32(cmap, off),
                read_u32(cmap, off + 4),
                read_u32(cmap, off + 8),
            ) else {
                continue;
            };
            if start_cp > end_cp || end_cp < PUA_START || start_cp > PUA_END {
                continue;
            }
            let lo = start_cp.max(PUA_START);
            let hi = end_cp.min(PUA_END);
            for cp in lo..=hi {
                let Some(gid_u32) = start_gid.checked_add(cp - start_cp) else {
                    continue;
                };
                if let Ok(gid) = usize::try_from(gid_u32)
                    && gid < num_glyphs
                {
                    out.insert(cp, gid);
                }
            }
        }
        if !out.is_empty() {
            break;
        }
    }
    out
}

fn extract_strike_pngs(
    strike: &[u8],
    num_glyphs: usize,
    cp_map: &HashMap<u32, usize>,
) -> HashMap<u32, Vec<u8>> {
    let mut out = HashMap::new();
    let Some(offsets_len) = num_glyphs.checked_add(1).and_then(|n| n.checked_mul(4)) else {
        return out;
    };
    let Some(offsets_end) = 4usize.checked_add(offsets_len) else {
        return out;
    };
    if offsets_end > strike.len() {
        return out;
    }
    for (&cp, &gid) in cp_map {
        let Some(pos) = 4usize.checked_add(gid.saturating_mul(4)) else {
            continue;
        };
        let (Some(g_start), Some(g_end)) = (
            read_u32(strike, pos).and_then(|v| usize::try_from(v).ok()),
            read_u32(strike, pos + 4).and_then(|v| usize::try_from(v).ok()),
        ) else {
            continue;
        };
        if g_end <= g_start || g_end - g_start <= 8 || g_end > strike.len() {
            continue;
        }
        let Some(entry) = strike.get(g_start..g_end) else {
            continue;
        };
        if entry.get(4..8) != Some(b"png ") {
            continue;
        }
        let payload = &entry[8..];
        if is_png(payload) {
            out.insert(cp, payload.to_vec());
        }
    }
    out
}

#[must_use]
pub(crate) fn extract_pua_pngs(data: &[u8]) -> HashMap<u32, Vec<u8>> {
    let Some(tables) = locate_tables(data) else {
        return HashMap::new();
    };
    let Some(num_glyphs) = read_u16(tables.maxp, 4).map(usize::from).filter(|&n| n > 0) else {
        return HashMap::new();
    };
    let cp_map = parse_cmap_pua(tables.cmap, num_glyphs);
    if cp_map.is_empty() {
        return HashMap::new();
    }
    let Some(num_strikes) = read_u32(tables.sbix, 4)
        .and_then(|v| usize::try_from(v).ok())
        .filter(|&n| n > 0 && n <= MAX_SBIX_STRIKES)
    else {
        return HashMap::new();
    };
    let Some(header_end) = 8usize.checked_add(num_strikes.saturating_mul(4)) else {
        return HashMap::new();
    };
    if header_end > tables.sbix.len() {
        return HashMap::new();
    }
    let mut best_ppem = 0u16;
    let mut best: HashMap<u32, Vec<u8>> = HashMap::new();
    for i in 0..num_strikes {
        let Some(strike_off) =
            read_u32(tables.sbix, 8 + i * 4).and_then(|v| usize::try_from(v).ok())
        else {
            continue;
        };
        let Some(strike) = tables.sbix.get(strike_off..) else {
            continue;
        };
        let Some(ppem) = read_u16(strike, 0) else {
            continue;
        };
        if ppem < best_ppem && !best.is_empty() {
            continue;
        }
        let extracted = extract_strike_pngs(strike, num_glyphs, &cp_map);
        if !extracted.is_empty() && (best.is_empty() || ppem > best_ppem) {
            best_ppem = ppem;
            best = extracted;
        }
    }
    best
}
