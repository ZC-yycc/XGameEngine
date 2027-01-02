//! 固定步属于编辑器应用。窗口重绘只观察同一份试玩世界。
use super::game_input::GameInput;
use super::*;
use crate::play::PlayFrame;
use std::time::{Duration, Instant};
use xgc_host::WindowAudio;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Control {
    PlayStop,
    PauseResume,
    Step,
    Mute,
}

#[derive(Default)]
pub(super) struct Playback<'a> {
    trust: NativePluginTrust<'a>,
    pub input: GameInput,
    audio: WindowAudio,
    pub muted: bool,
}

impl<'a> Playback<'a> {
    pub fn new(trust: NativePluginTrust<'a>) -> Self {
        Self {
            trust,
            ..Self::default()
        }
    }

    fn interrupt(&mut self, state: &mut EditorState) {
        self.input = GameInput::default();
        if let Some(play) = &mut state.play {
            play.runner.clear_input();
        }
        self.audio.clear();
    }

    pub fn command(
        &mut self,
        state: &mut EditorState,
        command: Control,
        size: [u32; 2],
    ) -> Result<(), String> {
        match command {
            Control::PlayStop if state.is_playing() => {
                self.interrupt(state);
                state.stop();
            }
            Control::PlayStop => {
                state
                    .play(self.trust)
                    .map_err(|message| state.play_log.feedback(message))?;
            }
            Control::PauseResume if state.is_playing() => {
                self.interrupt(state);
                if state.is_paused() {
                    state.resume();
                } else {
                    state.pause();
                }
            }
            Control::Step if state.is_paused() => {
                self.interrupt(state);
                state
                    .step_at(size)
                    .map_err(|e| state.play_log.feedback(e))?;
            }
            Control::Mute => {
                self.muted = !self.muted;
                self.audio.clear();
            }
            _ => return Err("Pause Play before stepping.".into()),
        }
        Ok(())
    }

    /// 返回下一次检查的绝对时间。暂停只保留脚本重载的截止时间。
    pub fn update(
        &mut self,
        state: &mut EditorState,
        size: [u32; 2],
        now: Instant,
        feedback: &mut Option<Result<String, String>>,
    ) -> Option<Instant> {
        let (scan, message) = state.scan_play_scripts(now)?;
        if let Some(message) = message {
            *feedback = Some(Ok(message));
        }
        let elapsed = match state.begin_play_frame(now) {
            PlayFrame::First => Duration::ZERO,
            PlayFrame::Elapsed(elapsed) => elapsed,
            PlayFrame::Paused | PlayFrame::Late => return Some(now + scan),
            PlayFrame::Stopped => return None,
        };
        self.input.device.resize(size);
        let scene = state.play_scene_generation();
        let result =
            state.advance_play_with_io(elapsed, Some(&mut self.input.device), |pcm, switched| {
                if switched {
                    self.audio.clear();
                } else if !self.muted {
                    self.audio.submit(pcm);
                }
            });
        if state.play_scene_generation() != scene {
            self.input.release();
        }
        let wait = match result {
            Ok(wait) => wait.map_or(scan, |next| next.min(scan)),
            Err(error) => {
                self.interrupt(state);
                *feedback = Some(Err(state.play_log.feedback(error)));
                scan
            }
        };
        Some(now + wait)
    }
}
