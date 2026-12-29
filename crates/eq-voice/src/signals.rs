//! Synthetic signals.

/// Synthetic speech that an [`Enroller`](crate::Enroller) accepts, for tests and
/// demonstrations without a microphone.
pub fn demo_speech(seconds: f32) -> Vec<f32> {
    speech(MAN, seconds, crate::SAMPLE_RATE as f32)
}

/// Something like a voice: a gliding tone with overtones, in syllables.
#[cfg(test)]
pub(crate) fn voice(seconds: f32, rate: f32) -> Vec<f32> {
    let mut phase = 0.0;
    (0..(seconds * rate) as usize)
        .map(|i| {
            let t = i as f32 / rate;
            phase += (130.0 + 30.0 * (3.0 * t).sin()) / rate;
            let overtone = |k: i32| (std::f32::consts::TAU * phase * k as f32).sin() / k as f32;
            (1..20).map(overtone).sum::<f32>() * 0.1 * (9.0 * t).sin().max(0.0)
        })
        .collect()
}

/// White noise at about -39 dB.
#[cfg(test)]
pub(crate) fn noise(n: usize) -> Vec<f32> {
    let mut seed = 1u32;
    let mut next = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as f32 / (1 << 23) as f32 - 1.0
    };
    (0..n).map(|_| next() * 0.02).collect()
}

pub(crate) struct Speaker {
    pitch: f32,
    /// Smaller mouths have higher resonances.
    size: f32,
}

/// Two who sound different to the speaker network.
pub(crate) const MAN: Speaker = Speaker {
    pitch: 80.0,
    size: 1.2,
};
#[cfg(test)]
pub(crate) const CHILD: Speaker = Speaker {
    pitch: 350.0,
    size: 0.65,
};

/// The vocal cords open and close at a certain pitch, and the
/// sound goes through the resonances of a mouth that moves from vowel to vowel,
/// with a hiss in between.
pub(crate) fn speech(speaker: Speaker, seconds: f32, rate: f32) -> Vec<f32> {
    const VOWELS: [[f32; 5]; 5] = [
        [730.0, 1090.0, 2440.0, 3400.0, 4500.0],
        [530.0, 1840.0, 2480.0, 3500.0, 4600.0],
        [270.0, 2290.0, 3010.0, 3700.0, 4700.0],
        [570.0, 840.0, 2410.0, 3300.0, 4400.0],
        [300.0, 870.0, 2240.0, 3300.0, 4400.0],
    ];
    const WIDTHS: [f32; 5] = [70.0, 90.0, 120.0, 175.0, 250.0];
    const SYLLABLE: f32 = 0.2;
    /// Share of a syllable that is a hiss.
    const HISS: f32 = 0.3;
    let Speaker { pitch, size } = speaker;
    let mut seed = 7u32;
    let mut random = move || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as f32 / (1 << 24) as f32
    };
    let mut voice = [[0.0f32; 2]; 5];
    let mut hiss = [[0.0f32; 2]; 1];
    let resonate = |memory: &mut [[f32; 2]], hz: &[f32], widths: &[f32], mut x: f32| {
        for (([y1, y2], hz), width) in memory.iter_mut().zip(hz).zip(widths) {
            let r = (-std::f32::consts::PI * width / rate).exp();
            let turn = 2.0 * r * (std::f32::consts::TAU * hz / rate).cos();
            let y = x * (1.0 - turn + r * r) + turn * *y1 - r * r * *y2;
            (*y2, *y1) = (*y1, y);
            x = y;
        }
        x
    };
    let (mut from, mut to) = (VOWELS[0], VOWELS[1]);
    let (mut syllable, mut phase, mut melody, mut stress) = (0, 0.0, 1.0, 1.0);
    let mut out = Vec::new();
    for i in 0..(seconds * rate) as usize {
        let t = i as f32 / rate / SYLLABLE;
        if t as usize != syllable {
            syllable = t as usize;
            from = to;
            to = VOWELS[(random() * 5.0) as usize];
            melody = 0.9 + 0.2 * random();
            // Every ninth syllable is a pause.
            stress = if syllable % 9 == 8 {
                0.0
            } else {
                0.5 + 0.5 * random()
            };
        }
        let t = t.fract();
        phase = (phase + pitch * (melody - 0.1 * t) * (0.99 + 0.02 * random()) / rate).fract();
        // Slope of the air flow: slowly open, quickly shut, closed.
        let flow = match phase {
            p if p < 0.4 => 6.0 * p / 0.4 * (1.0 - p / 0.4) * 0.16,
            p if p < 0.56 => -2.0 * (p - 0.4) / 0.16,
            _ => 0.0,
        };
        let noise = random() - 0.5;
        let vowel = ((t - HISS) / (1.0 - HISS)).max(0.0);
        let loud = stress * (vowel * std::f32::consts::PI).sin().sqrt();
        let hz: [f32; 5] =
            std::array::from_fn(|k| (from[k] + (to[k] - from[k]) * (vowel * 2.0).min(1.0)) / size);
        let sound = resonate(&mut voice, &hz, &WIDTHS, loud * (flow + 0.03 * noise));
        let burst =
            stress * (t / HISS * std::f32::consts::PI).sin().max(0.0) * (t < HISS) as u8 as f32;
        out.push(sound + 0.3 * resonate(&mut hiss, &[6000.0 / size], &[2500.0], burst * noise));
    }
    let peak = out.iter().fold(0f32, |peak, x| peak.max(x.abs()));
    out.iter().map(|x| x / peak * 0.5).collect()
}
