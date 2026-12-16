//! NumPy 2.5.4 uses Intel SVML for contiguous float32 log10 on Linux x86-64-v4.
//! A one-bit change in normalized features can change Whisper's winning beam.
//! This is the positive, normal input path of svml_z0_log10_s_la.s, expressed
//! in scalar Rust. The caller clamps mel power to at least 1e-10.
//! Copyright (C) 2023 Intel Corporation. SPDX-License-Identifier: BSD-3-Clause
//! See packaging/notices/linux/NumPy-SVML.txt for the license.

pub(super) fn use_svml() -> bool {
    is_x86_feature_detected!("avx512f")
        && is_x86_feature_detected!("avx512cd")
        && is_x86_feature_detected!("avx512bw")
        && is_x86_feature_detected!("avx512dq")
        && is_x86_feature_detected!("avx512vl")
        && is_x86_feature_detected!("avx2")
        && is_x86_feature_detected!("fma")
        && is_x86_feature_detected!("f16c")
        && is_x86_feature_detected!("bmi1")
        && is_x86_feature_detected!("bmi2")
        && is_x86_feature_detected!("lzcnt")
        && is_x86_feature_detected!("movbe")
}

// One polynomial per high nibble of the fraction. Keep the coefficients
// as binary32 bits so the four fused operations round exactly as in SVML.
const COEFFICIENTS: [[u32; 4]; 16] = [
    [0xbdc9ae9b, 0x3e13d888, 0xbe5e5a9b, 0x3ede5bd8],
    [0xbda6fcf4, 0x3e10a87c, 0xbe5e2677, 0x3ede5b45],
    [0xbd8bac76, 0x3e0b95c3, 0xbe5d83f5, 0x3ede57d8],
    [0xbd6bca30, 0x3e057f0b, 0xbe5c6016, 0x3ede4eb1],
    [0xbd48a99b, 0x3dfde038, 0xbe5abd0b, 0x3ede3d37],
    [0xbd2c0a9f, 0x3df080d9, 0xbe58a6fd, 0x3ede2166],
    [0xbd1480db, 0x3de34c1e, 0xbe562e02, 0x3eddf9d9],
    [0xbd00faf2, 0x3dd68333, 0xbe5362f8, 0x3eddc5bb],
    [0xbe823aa9, 0x3dac6e8e, 0xbe68e27c, 0x3ede08ed],
    [0xbe656348, 0x3dd54a51, 0xbe646747, 0x3ede32e7],
    [0xbe4afbb9, 0x3df30f40, 0xbe619a73, 0x3ede4967],
    [0xbe346895, 0x3e04235d, 0xbe5ff05a, 0x3ede5490],
    [0xbe20ffff, 0x3e0b7033, 0xbe5f0570, 0x3ede597f],
    [0xbe103a0b, 0x3e102c90, 0xbe5e92d0, 0x3ede5b50],
    [0xbe01a91c, 0x3e12ebad, 0xbe5e662b, 0x3ede5bca],
    [0xbde9e84e, 0x3e141ff8, 0xbe5e5c08, 0x3ede5bd9],
];

pub(super) fn log_power(power: f32) -> f32 {
    let bits = power.to_bits();
    let fraction = bits & 0x7f_ffff;
    // Reduce to [0.75, 1.5) by folding the upper half into the next exponent.
    let adjust = fraction >> 22;
    let exponent = (bits >> 23) as i32 - 127 + adjust as i32;
    let mantissa = f32::from_bits(((127 - adjust) << 23) | fraction);
    let x = mantissa - 1.;
    let [a, b, c, d] = COEFFICIENTS[(fraction >> 19) as usize].map(f32::from_bits);
    let scale = exponent as f32 * std::f32::consts::LOG10_2;
    a.mul_add(x, b)
        .mul_add(x, c)
        .mul_add(x, d)
        .mul_add(x, scale)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_numpy_x86_v4_across_all_intervals_and_exponents() {
        // NumPy float32 log10 at interval midpoints and at the power floor,
        // normalization boundaries and exact powers of two.
        let expected = [
            0x3c5af484, 0x3d1f688d, 0x3d812146, 0x3daff402, 0x3ddc6f27, 0x3e0365eb, 0x3e179db5,
            0x3e2af463, 0x3e3d7cbb, 0x3e4f473e, 0x3e60628b, 0x3e70db9b, 0x3e805f03, 0x3e880a19,
            0x3e8f73bc, 0x3e96a026,
        ];
        for (i, bits) in expected.into_iter().enumerate() {
            let input = 1. + (i as f32 + 0.5) / 16.;
            assert_eq!(log_power(input).to_bits(), bits);
        }
        let inputs = [1e-10, 0.125, 0.5, 0.75, 1., 1.5, 2., 512.];
        assert_eq!(
            inputs.map(|v| log_power(v).to_bits()),
            [
                0xc1200001, 0xbf6730e8, 0xbe9a209b, 0xbdffdfe2, 0x00000000, 0x3e345145, 0x3e9a209b,
                0x402d64ae
            ]
        );
    }
}
