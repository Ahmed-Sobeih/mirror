//! File-import profile for a controlled, normalized comparison baseline.
use serde::{Deserialize, Serialize};

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Capture {
    pub version: u16,
    pub source: String,
    pub fingerprint: Option<Fingerprint>,
    pub ecg: Option<Ecg>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Fingerprint {
    pub finger: Finger,
    pub quality: u8,
    pub features: [u16; 16],
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Finger {
    LeftLittle,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Ecg {
    pub quality: u8,
    pub beats: u16,
    pub rr_ms: u16,
    pub pr_ms: u16,
    pub qrs_ms: u16,
    pub qtc_ms: u16,
    pub p_uv: u16,
    pub r_uv: u16,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Distance {
    Close,
    Middle,
    Far,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Comparison {
    Match,
    Distinct,
    Inconclusive,
}

impl Capture {
    pub fn complete(&self) -> bool {
        self.version == 1
            && !self.source.is_empty()
            && self.source.len() <= 64
            && self.fingerprint.as_ref().is_some_and(Fingerprint::usable)
            && self.ecg.as_ref().is_some_and(Ecg::usable)
    }

    pub fn has_close_modality(&self, other: &Self) -> bool {
        self.version == 1
            && other.version == 1
            && (self
                .fingerprint
                .as_ref()
                .zip(other.fingerprint.as_ref())
                .is_some_and(|(a, b)| a.usable() && b.usable() && a.distance(b) == Distance::Close)
                || self
                    .ecg
                    .as_ref()
                    .zip(other.ecg.as_ref())
                    .is_some_and(|(a, b)| {
                        a.usable() && b.usable() && a.distance(b) == Distance::Close
                    }))
    }

    pub fn compare(&self, other: &Self) -> Comparison {
        if !self.complete() || !other.complete() {
            return Comparison::Inconclusive;
        }
        let fingerprint = self
            .fingerprint
            .as_ref()
            .zip(other.fingerprint.as_ref())
            .map(|(first, second)| first.distance(second));
        let ecg = self
            .ecg
            .as_ref()
            .zip(other.ecg.as_ref())
            .map(|(first, second)| first.distance(second));
        match (fingerprint, ecg) {
            (Some(Distance::Close), Some(Distance::Close)) => Comparison::Match,
            (Some(Distance::Far), Some(Distance::Far)) => Comparison::Distinct,
            _ => Comparison::Inconclusive,
        }
    }
}

impl Fingerprint {
    fn usable(&self) -> bool {
        (60..=100).contains(&self.quality)
            && self.features.iter().all(|value| *value <= 1_000)
            && self.features.iter().min() != self.features.iter().max()
    }

    fn distance(&self, other: &Self) -> Distance {
        let sum: u32 = self
            .features
            .iter()
            .zip(other.features)
            .map(|(first, second)| u32::from(first.abs_diff(second)))
            .sum();
        classify(sum, 16 * 12, 16 * 70)
    }
}

impl Ecg {
    fn features(&self) -> [u16; 6] {
        [
            self.rr_ms,
            self.pr_ms,
            self.qrs_ms,
            self.qtc_ms,
            self.p_uv,
            self.r_uv,
        ]
    }

    fn usable(&self) -> bool {
        (60..=100).contains(&self.quality)
            && (8..=512).contains(&self.beats)
            && self
                .features()
                .iter()
                .zip([
                    250..=2_500,
                    50..=400,
                    30..=350,
                    150..=850,
                    5..=1_500,
                    30..=5_000,
                ])
                .all(|(feature, range)| range.contains(feature))
    }

    fn distance(&self, other: &Self) -> Distance {
        let sum: u32 = self
            .features()
            .iter()
            .zip(other.features())
            .zip([60, 15, 10, 25, 30, 100])
            .map(|((first, second), tolerance)| {
                u32::from(first.abs_diff(second)) * 1000 / tolerance
            })
            .sum();
        classify(sum, 6_000, 15_000)
    }
}

fn classify(value: u32, close: u32, far: u32) -> Distance {
    if value <= close {
        Distance::Close
    } else if value >= far {
        Distance::Far
    } else {
        Distance::Middle
    }
}
