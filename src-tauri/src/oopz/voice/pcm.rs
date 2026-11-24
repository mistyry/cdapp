fn to_mono_i16(samples: &[i16], channels: u16) -> Vec<i16> {
    if channels <= 1 {
        return samples.to_vec();
    }
    let ch = usize::from(channels);
    samples
        .chunks_exact(ch)
        .map(|frame| {
            let sum: i32 = frame.iter().map(|&s| i32::from(s)).sum();
            i16::try_from(sum / i32::from(channels)).unwrap_or(0)
        })
        .collect()
}

#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
fn resample_mono_to_48k(samples: &[i16], rate: u32) -> Vec<i16> {
    if samples.is_empty() || rate == 0 || rate == crate::audio::dsp::RATE {
        return samples.to_vec();
    }
    let target = u128::from(crate::audio::dsp::RATE);
    let src_rate = u128::from(rate);
    let out_len_u128 = ((samples.len() as u128 * target + src_rate / 2) / src_rate).max(1);
    let out_len = usize::try_from(out_len_u128).unwrap_or(usize::MAX);
    if samples.len() == 1 {
        return vec![samples[0]; out_len];
    }
    let max_idx = samples.len() - 1;
    let step = f64::from(rate) / f64::from(crate::audio::dsp::RATE);
    (0..out_len)
        .map(|i| {
            let pos = (i as f64) * step;
            let idx0 = (pos.floor() as usize).min(max_idx);
            let idx1 = (idx0 + 1).min(max_idx);
            let frac = pos - idx0 as f64;
            let a = f64::from(samples[idx0]);
            let b = f64::from(samples[idx1]);
            let val = a + (b - a) * frac;
            val.round().clamp(f64::from(i16::MIN), f64::from(i16::MAX)) as i16
        })
        .collect()
}

pub(super) fn normalize_downlink_pcm(
    samples: &[i16],
    rate: u32,
    channels: u16,
) -> std::borrow::Cow<'_, [i16]> {
    let mono = if channels <= 1 {
        std::borrow::Cow::Borrowed(samples)
    } else {
        std::borrow::Cow::Owned(to_mono_i16(samples, channels))
    };
    if rate == 0 || rate == crate::audio::dsp::RATE || mono.is_empty() {
        return mono;
    }
    std::borrow::Cow::Owned(resample_mono_to_48k(&mono, rate))
}
