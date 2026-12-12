//! Mix the original failure effect once over looping music on a shared PCM clock.
use crate::{decode_vorbis, vorbis::MAX_SAMPLES, DecodedClip};
use std::ptr;

pub(crate) const FAILURE_RATE: u32 = 44_100;
const CHANNELS: usize = 2;

unsafe extern "C" {
    fn r2m_audio_to_stereo_44100(
        input: *const i16,
        input_frames: u64,
        channels: u32,
        rate: u32,
        output: *mut i16,
        output_frames: u64,
    ) -> u64;
}

pub struct FailureSound {
    effect: Option<Vec<i16>>,
    music: Option<Vec<i16>>,
}

impl FailureSound {
    pub fn decode(effect: Option<&[u8]>, music: Option<&[u8]>) -> Result<Option<Self>, String> {
        Self::new(
            effect.map(decode_vorbis).transpose()?,
            music.map(decode_vorbis).transpose()?,
        )
    }

    fn new(
        effect: Option<DecodedClip>,
        music: Option<DecodedClip>,
    ) -> Result<Option<Self>, String> {
        let effect = effect.map(stereo).transpose()?;
        let music = music.map(stereo).transpose()?;
        Ok((effect.is_some() || music.is_some()).then_some(Self { effect, music }))
    }

    pub(crate) fn mix_at(&self, offset: usize, output: &mut [i16]) {
        if let Some(music) = &self.music {
            let first = (offset % (music.len() / CHANNELS)) * CHANNELS;
            let count = (music.len() - first).min(output.len());
            output[..count].copy_from_slice(&music[first..first + count]);
            for block in output[count..].chunks_mut(music.len()) {
                block.copy_from_slice(&music[..block.len()]);
            }
        } else {
            output.fill(0);
        }
        if let Some(effect) = self.effect.as_deref() {
            if let Some(remaining) = offset
                .checked_mul(CHANNELS)
                .and_then(|start| effect.get(start..))
            {
                for (sample, accent) in output.iter_mut().zip(remaining) {
                    *sample = sample.saturating_add(*accent);
                }
            }
        }
    }
}

fn stereo(clip: DecodedClip) -> Result<Vec<i16>, String> {
    if clip.channels() == CHANNELS as u32 && clip.sample_rate() == FAILURE_RATE {
        return Ok(clip.into_samples());
    }
    // A null destination queries the size. The clip remains live across both calls.
    let convert = |output, frames| unsafe {
        r2m_audio_to_stereo_44100(
            clip.samples().as_ptr(),
            clip.frames() as u64,
            clip.channels(),
            clip.sample_rate(),
            output,
            frames,
        )
    };
    let frames = convert(ptr::null_mut(), 0);
    if frames == 0 || frames > (MAX_SAMPLES / CHANNELS) as u64 {
        return Err("Invalid or oversized stereo failure clip".into());
    }
    let mut samples = vec![0; frames as usize * CHANNELS];
    let written = convert(samples.as_mut_ptr(), frames);
    if written == 0 || written > frames {
        return Err("Could not convert failure sound to stereo".into());
    }
    samples.truncate(written as usize * CHANNELS);
    Ok(samples)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effect_is_one_shot_and_music_wraps_at_absolute_seek_position() {
        let effect = DecodedClip::new(vec![15, -15, 200, -200], 2, FAILURE_RATE).unwrap();
        let music =
            DecodedClip::new(vec![100, 200, 32700, -32700, 300, 400], 2, FAILURE_RATE).unwrap();
        let sound = FailureSound::new(Some(effect), Some(music))
            .unwrap()
            .unwrap();
        let mut output = [0; 8];
        sound.mix_at(0, &mut output);
        assert_eq!(output, [115, 185, i16::MAX, i16::MIN, 300, 400, 100, 200]);
        sound.mix_at(5, &mut output);
        assert_eq!(output, [300, 400, 100, 200, 32700, -32700, 300, 400]);
    }

    #[test]
    fn mono_input_is_converted_and_effect_finishes_in_silence() {
        let effect = DecodedClip::new(vec![500; 2205], 1, 22050).unwrap();
        let sound = FailureSound::new(Some(effect), None).unwrap().unwrap();
        let samples = sound.effect.as_ref().unwrap();
        assert!((4400..=4420).contains(&(samples.len() / 2)));
        assert!(samples.chunks_exact(2).all(|frame| frame[0] == frame[1]));
        assert!(samples.iter().any(|&sample| sample != 0));
        let mut output = [1; 8];
        sound.mix_at(FAILURE_RATE as usize, &mut output);
        assert_eq!(output, [0; 8]);
    }
}
