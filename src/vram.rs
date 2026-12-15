//! Video memory in use per graphics card, from Windows' "GPU Adapter Memory" counter
//! (the number Task Manager shows as "Dedicated GPU memory").

use std::collections::HashMap;

use windows::Win32::System::Performance::*;
use windows::core::w;

/// Keeps an open counter query; reading it is cheap enough to do every second.
pub struct VramCounter {
    query: PDH_HQUERY,
    counter: PDH_HCOUNTER,
}

impl VramCounter {
    pub fn open() -> Option<Self> {
        unsafe {
            let mut query = PDH_HQUERY::default();
            let mut counter = PDH_HCOUNTER::default();
            if PdhOpenQueryW(None, 0, &mut query) != 0 {
                return None;
            }
            if PdhAddEnglishCounterW(
                query,
                w!(r"\GPU Adapter Memory(*)\Dedicated Usage"),
                0,
                &mut counter,
            ) != 0
            {
                PdhCloseQuery(query);
                return None;
            }
            Some(Self { query, counter })
        }
    }

    /// Video memory in use per card name (as the driver names it), in bytes.
    pub fn used_by_name(&self) -> HashMap<String, u64> {
        let used = used_by_card(&self.samples());
        crate::sensors::windows::adapters()
            .into_iter()
            .filter_map(|a| Some((a.name, *used.get(&a.luid)?)))
            .collect()
    }

    fn samples(&self) -> Vec<(String, i64)> {
        unsafe {
            if PdhCollectQueryData(self.query) != 0 {
                return Vec::new();
            }
            let (mut size, mut count) = (0u32, 0u32);
            if PdhGetFormattedCounterArrayW(
                self.counter,
                PDH_FMT_LARGE,
                &mut size,
                &mut count,
                None,
            ) != PDH_MORE_DATA
            {
                return Vec::new();
            }
            // The buffer holds the item array followed by the instance name strings it points to.
            let mut buf = vec![0u64; (size as usize).div_ceil(8)];
            let items = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
            if PdhGetFormattedCounterArrayW(
                self.counter,
                PDH_FMT_LARGE,
                &mut size,
                &mut count,
                Some(items),
            ) != 0
            {
                return Vec::new();
            }
            std::slice::from_raw_parts(items, count as usize)
                .iter()
                .map(|item| {
                    (
                        item.szName.to_string().unwrap_or_default(),
                        item.FmtValue.Anonymous.largeValue,
                    )
                })
                .collect()
        }
    }
}

impl Drop for VramCounter {
    fn drop(&mut self) {
        unsafe {
            PdhCloseQuery(self.query);
        }
    }
}

/// Sums counter samples per graphics card. Counter instances are named
/// "luid_0x<high>_0x<low>_phys_<n>"; the LUID identifies the card.
fn used_by_card(samples: &[(String, i64)]) -> HashMap<u64, u64> {
    let mut used = HashMap::new();
    for (name, bytes) in samples {
        if let Some(luid) = parse_luid(name) {
            *used.entry(luid).or_default() += (*bytes).max(0) as u64;
        }
    }
    used
}

fn parse_luid(name: &str) -> Option<u64> {
    let mut parts = name.strip_prefix("luid_0x")?.split('_');
    let high = u32::from_str_radix(parts.next()?, 16).ok()?;
    let low = u32::from_str_radix(parts.next()?.strip_prefix("0x")?, 16).ok()?;
    Some(((high as u64) << 32) | low as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counter_names_are_matched_to_cards_by_their_id_and_summed() {
        let samples = [
            (
                "luid_0x00000000_0x0000d217_phys_0".to_string(),
                3_000_000_000,
            ),
            ("luid_0x00000000_0x0000d217_phys_1".to_string(), 500_000_000), // second chip on the same card
            ("luid_0x00000001_0x00011a95_phys_0".to_string(), 0),
            ("not a gpu".to_string(), 42),
        ];
        let used = used_by_card(&samples);
        assert_eq!(used.get(&0xd217), Some(&3_500_000_000));
        assert_eq!(used.get(&((1 << 32) | 0x11a95)), Some(&0));
        assert_eq!(used.len(), 2);
    }
}
