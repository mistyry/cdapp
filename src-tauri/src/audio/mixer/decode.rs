use super::super::dsp::RATE;

pub trait Decode: Send {
    fn decode(&mut self, packet: &[u8], out: &mut [f32], fec: bool) -> usize;
    fn conceal(&mut self, out: &mut [f32]) -> usize;
}

struct Opus(opus::Decoder);

impl Decode for Opus {
    fn decode(&mut self, packet: &[u8], out: &mut [f32], fec: bool) -> usize {
        match self.0.decode_float(packet, out, fec) {
            Ok(n) => n,
            Err(e) => {
                log::debug!("Opus 解码失败：{e}");
                0
            }
        }
    }

    fn conceal(&mut self, out: &mut [f32]) -> usize {
        self.0.decode_float(&[], out, false).unwrap_or(0)
    }
}

#[allow(clippy::missing_errors_doc)]
pub fn opus_decoder() -> Result<Box<dyn Decode>, opus::Error> {
    Ok(Box::new(Opus(opus::Decoder::new(
        RATE,
        opus::Channels::Mono,
    )?)))
}

pub(super) fn make_opus() -> Option<Box<dyn Decode>> {
    opus_decoder()
        .map_err(|e| log::warn!("Opus 解码器初始化失败：{e}"))
        .ok()
}
