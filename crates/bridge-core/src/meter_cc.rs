//! Console 1 meter transport for DAW protocol 1.3: meters travel as 14-bit MIDI CC pairs, not as
//! a `meter` field inside `trackBatch` SysEx. A meter's number is its position in the most recent
//! `activeTracks` list from Console 1. Left is on MIDI channel 1, right on MIDI channel 2; the MSB
//! is on CC `2 * index`, the LSB on CC `2 * index + 1`. Reference: the DAW scripts shipped inside
//! Softube On-Screen Display 2.6.48 (`sendMeterAsCc`).

/// 128 CC numbers / 2 per meter.
pub const METER_MAX_METERS: usize = 64;

const METER_CC_STATUS_LEFT: u8 = 0xb0;
const METER_CC_STATUS_RIGHT: u8 = 0xb1;
const METER_CC_MAX_VALUE: f64 = 16383.0;

/// The four CC messages for one meter, or `None` if `index` is beyond what CC can address.
/// `norm` is Console 1's 0..1 meter scale and is clamped to it.
pub fn build_meter_cc_messages(index: usize, norm: f64) -> Option<[[u8; 3]; 4]> {
    if index >= METER_MAX_METERS {
        return None;
    }
    let value = (norm.clamp(0.0, 1.0) * METER_CC_MAX_VALUE) as u16;
    let msb = (value >> 7) as u8;
    let lsb = (value & 0x7f) as u8;
    let msb_cc = (index * 2) as u8;
    let lsb_cc = msb_cc + 1;
    Some([
        [METER_CC_STATUS_LEFT, msb_cc, msb],
        [METER_CC_STATUS_LEFT, lsb_cc, lsb],
        [METER_CC_STATUS_RIGHT, msb_cc, msb],
        [METER_CC_STATUS_RIGHT, lsb_cc, lsb],
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_scale_sets_both_bytes_on_both_channels() {
        assert_eq!(
            build_meter_cc_messages(0, 1.0),
            Some([
                [0xb0, 0, 127],
                [0xb0, 1, 127],
                [0xb1, 0, 127],
                [0xb1, 1, 127]
            ])
        );
    }

    #[test]
    fn index_selects_the_cc_pair_and_value_splits_into_14_bits() {
        // 0.5 * 16383 = 8191 = (63 << 7) | 127
        assert_eq!(
            build_meter_cc_messages(3, 0.5),
            Some([[0xb0, 6, 63], [0xb0, 7, 127], [0xb1, 6, 63], [0xb1, 7, 127]])
        );
    }

    #[test]
    fn out_of_range_values_are_clamped() {
        assert_eq!(
            build_meter_cc_messages(1, -1.0),
            build_meter_cc_messages(1, 0.0)
        );
        assert_eq!(
            build_meter_cc_messages(1, 2.0),
            build_meter_cc_messages(1, 1.0)
        );
    }

    #[test]
    fn index_beyond_cc_space_is_rejected() {
        assert!(build_meter_cc_messages(63, 0.0).is_some());
        assert_eq!(build_meter_cc_messages(64, 0.0), None);
    }
}
