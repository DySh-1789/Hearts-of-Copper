use std::f32::consts::TAU;

use bevy::audio::{AudioPlayer, AudioSource, PlaybackSettings, Volume};
use bevy::prelude::*;

use crate::SimResource;

/// Procedural sound effects synthesized deterministically into embedded PCM WAV buffers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiSfx {
    CopperClick,
    Telegraph,
    WarHorn,
}

/// Runtime audio toggle, cached procedural sound handles, and edge-detection trackers.
#[derive(Resource)]
pub struct AudioState {
    pub muted: bool,
    pub click: Handle<AudioSource>,
    pub telegraph: Handle<AudioSource>,
    pub war_horn: Handle<AudioSource>,
    last_pending_events: usize,
    last_total_wars: usize,
    last_winner_set: bool,
}

/// Queue of SFX triggered by egui panels during the current frame.
#[derive(Resource, Default)]
pub struct SfxQueue(pub Vec<UiSfx>);

impl SfxQueue {
    pub fn play(&mut self, sfx: UiSfx) {
        if self.0.len() < 4 {
            self.0.push(sfx);
        }
    }
}

pub fn setup_audio_system(mut commands: Commands, mut sources: ResMut<Assets<AudioSource>>) {
    let click = sources.add(AudioSource {
        bytes: synthesize_copper_click_wav().into(),
    });
    let telegraph = sources.add(AudioSource {
        bytes: synthesize_telegraph_wav().into(),
    });
    let war_horn = sources.add(AudioSource {
        bytes: synthesize_war_horn_wav().into(),
    });
    commands.insert_resource(AudioState {
        muted: false,
        click,
        telegraph,
        war_horn,
        last_pending_events: 0,
        last_total_wars: 0,
        last_winner_set: false,
    });
}

pub fn play_audio_events_system(
    mut commands: Commands,
    mut audio: ResMut<AudioState>,
    mut queue: ResMut<SfxQueue>,
    sim: Res<SimResource>,
) {
    let pending_ev = sim.0.events().pending_player_events.len();
    let total_wars = sim.0.military().at_war.len();
    let winner_set = sim.0.stats().winner_faction.is_some();

    if pending_ev > audio.last_pending_events {
        queue.play(UiSfx::Telegraph);
    }
    if total_wars > audio.last_total_wars || (winner_set && !audio.last_winner_set) {
        queue.play(UiSfx::WarHorn);
    }
    audio.last_pending_events = pending_ev;
    audio.last_total_wars = total_wars;
    audio.last_winner_set = winner_set;

    if audio.muted {
        queue.0.clear();
        return;
    }

    for sfx in queue.0.drain(..) {
        let (handle, vol) = match sfx {
            UiSfx::CopperClick => (audio.click.clone(), 0.25),
            UiSfx::Telegraph => (audio.telegraph.clone(), 0.30),
            UiSfx::WarHorn => (audio.war_horn.clone(), 0.32),
        };
        commands.spawn((
            AudioPlayer::new(handle),
            PlaybackSettings::DESPAWN.with_volume(Volume::Linear(vol)),
        ));
    }
}

fn encode_pcm16_wav(sample_rate: u32, samples: &[f32]) -> Vec<u8> {
    let num_samples = samples.len() as u32;
    let data_bytes = num_samples * 2;
    let mut out = Vec::with_capacity(44 + data_bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&(sample_rate * 2).to_le_bytes()); // byte rate
    out.extend_from_slice(&2u16.to_le_bytes()); // block align
    out.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    for &s in samples {
        let clamped = s.clamp(-1.0, 1.0);
        let pcm = (clamped * 32767.0) as i16;
        out.extend_from_slice(&pcm.to_le_bytes());
    }
    out
}

/// Crisp brushed-copper switch click (~22ms).
fn synthesize_copper_click_wav() -> Vec<u8> {
    let sr = 22_050u32;
    let len = (sr as f32 * 0.022) as usize;
    let mut samples = Vec::with_capacity(len);
    for i in 0..len {
        let t = i as f32 / sr as f32;
        let env = (-t * 190.0).exp();
        let body = (TAU * 1480.0 * t).sin() * 0.55 + (TAU * 2960.0 * t).sin() * 0.25;
        let tick = if i < 20 { 0.35 } else { 0.0 };
        samples.push((body * env + tick * (-t * 600.0).exp()) * 0.65);
    }
    encode_pcm16_wav(sr, &samples)
}

/// Morse-style telegraph dispatch double-tick (~210ms).
fn synthesize_telegraph_wav() -> Vec<u8> {
    let sr = 22_050u32;
    let len = (sr as f32 * 0.21) as usize;
    let mut samples = Vec::with_capacity(len);
    for i in 0..len {
        let t = i as f32 / sr as f32;
        let pulse = if t < 0.055 || (0.095..0.155).contains(&t) {
            1.0
        } else {
            0.0
        };
        let carrier = (TAU * 920.0 * t).sin() * 0.65 + (TAU * 1840.0 * t).sin() * 0.12;
        let edge_env = if pulse > 0.0 {
            let local_t = if t < 0.055 { t } else { t - 0.095 };
            (local_t / 0.004).min(1.0) * ((0.06 - local_t).max(0.0) / 0.006).min(1.0)
        } else {
            0.0
        };
        samples.push(carrier * edge_env * 0.55);
    }
    encode_pcm16_wav(sr, &samples)
}

/// Low 1936 brass horn fifth chord (~680ms).
fn synthesize_war_horn_wav() -> Vec<u8> {
    let sr = 22_050u32;
    let dur = 0.68f32;
    let len = (sr as f32 * dur) as usize;
    let mut samples = Vec::with_capacity(len);
    for i in 0..len {
        let t = i as f32 / sr as f32;
        let attack = (t / 0.075).min(1.0);
        let release = ((dur - t) / 0.24).clamp(0.0, 1.0);
        let env = attack * release;
        let f1 = 146.83f32; // D3
        let f2 = 220.00f32; // A3
        let horn1 = (TAU * f1 * t).sin() * 0.55
            + (TAU * f1 * 2.0 * t).sin() * 0.24
            + (TAU * f1 * 3.0 * t).sin() * 0.10;
        let horn2 = (TAU * f2 * t).sin() * 0.40 + (TAU * f2 * 2.0 * t).sin() * 0.16;
        samples.push((horn1 + horn2) * env * 0.42);
    }
    encode_pcm16_wav(sr, &samples)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synthesizes_valid_wav_headers() {
        for bytes in [
            synthesize_copper_click_wav(),
            synthesize_telegraph_wav(),
            synthesize_war_horn_wav(),
        ] {
            assert!(bytes.len() > 44);
            assert_eq!(&bytes[0..4], b"RIFF");
            assert_eq!(&bytes[8..12], b"WAVE");
            assert_eq!(&bytes[36..40], b"data");
        }
    }
}
