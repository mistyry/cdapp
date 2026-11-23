use serde_json::Value;

pub use crate::voice::health::*;

#[must_use]
pub fn up_stats(v: &Value) -> Option<UpStats> {
    let item = v
        .as_array()?
        .iter()
        .find(|x| x.get("type").and_then(Value::as_str) == Some("inbound-rtp"))?;
    let n = |k: &str| item.get(k).and_then(Value::as_u64).unwrap_or(0);
    Some(UpStats {
        score: u8::try_from(item.get("score").and_then(Value::as_u64)?.min(10)).ok()?,
        #[allow(clippy::cast_precision_loss)]
        loss: n("fractionLost").min(256) as f64 / 256.0,
        packets: n("packetCount"),
        lost: n("packetsLost"),
        bitrate: n("bitrate"),
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn parses_producer_stats_and_loss() {
        let v = json!([{"type": "inbound-rtp", "score": 10, "fractionLost": 64,
            "packetCount": 380, "packetsLost": 2, "bitrate": 72400}]);
        let s = up_stats(&v).unwrap();
        assert_eq!((s.score, s.packets, s.lost, s.bitrate), (10, 380, 2, 72400));
        assert!((s.loss - 0.25).abs() < 1e-9);
        assert_eq!(up_stats(&json!([])), None);
        assert_eq!(up_stats(&json!({})), None);
        assert_eq!(down_loss(10, 0), None);
        assert_eq!(down_loss(90, 10), Some(0.1));
    }
}
