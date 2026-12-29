//! Procedural posture animation: stateless presets, and playback for the characters of a scene.

use crate::character::{DefaultPostures, Posture};
use crate::limits::{FPS_RANGE, SPEED_RANGE};
use std::f32::consts::TAU;
use std::fmt;
use std::str::FromStr;
use std::time::Duration;

/// A built-in seamless procedural animation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize, schemars::JsonSchema)
)]
#[cfg_attr(feature = "serde", serde(rename_all = "kebab-case"))]
pub enum AnimationPreset {
    #[default]
    Idle,
    Walk,
    Run,
    Wave,
    Fly,
}

impl FromStr for AnimationPreset {
    type Err = InvalidAnimationPreset;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.to_ascii_lowercase().as_str() {
            "idle" => Ok(Self::Idle),
            "walk" => Ok(Self::Walk),
            "run" => Ok(Self::Run),
            "wave" => Ok(Self::Wave),
            "fly" => Ok(Self::Fly),
            _ => Err(InvalidAnimationPreset(value.to_owned())),
        }
    }
}

impl fmt::Display for AnimationPreset {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A string did not name an [`AnimationPreset`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidAnimationPreset(pub String);

impl fmt::Display for InvalidAnimationPreset {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "expected idle, walk, run, wave, or fly, got '{}'",
            self.0
        )
    }
}

impl std::error::Error for InvalidAnimationPreset {}

/// What a character does at the end of its animation's cycle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize, schemars::JsonSchema)
)]
#[cfg_attr(feature = "serde", serde(rename_all = "kebab-case"))]
pub enum LoopMode {
    /// Repeat the cycle.
    #[default]
    Loop,
    /// Play the cycle once, then hold its last pose.
    Once,
}

impl LoopMode {
    /// Both loop modes, in a stable order.
    pub const ALL: &'static [Self] = &[Self::Loop, Self::Once];

    /// The canonical lower-case name, shared by `FromStr`, `Display`, and serde.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Loop => "loop",
            Self::Once => "once",
        }
    }
}

impl fmt::Display for LoopMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A string did not name a [`LoopMode`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidLoopMode;

impl fmt::Display for InvalidLoopMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("expected loop or once")
    }
}

impl std::error::Error for InvalidLoopMode {}

impl FromStr for LoopMode {
    type Err = InvalidLoopMode;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.to_ascii_lowercase().as_str() {
            "loop" => Ok(Self::Loop),
            "once" => Ok(Self::Once),
            _ => Err(InvalidLoopMode),
        }
    }
}

/// The playback position that all characters of a [`crate::scene::Scene`] share.
///
/// The clock only counts: it owns speed, play/pause, seeking, and the long-frame-gap policy, and
/// its position grows without wrapping. Whether an animation repeats or ends is up to each
/// character.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AnimationClock {
    position: Duration,
    speed: f32,
    playing: bool,
}

impl AnimationClock {
    const MAX_FRAME_GAP: Duration = Duration::from_millis(250);

    /// Create a paused clock at position zero.
    pub(crate) fn new() -> Self {
        Self {
            position: Duration::ZERO,
            speed: 1.0,
            playing: false,
        }
    }

    pub fn position(&self) -> Duration {
        self.position
    }

    pub fn speed(&self) -> f32 {
        self.speed
    }

    pub fn is_playing(&self) -> bool {
        self.playing
    }

    pub fn play(&mut self) {
        self.playing = true;
    }

    pub fn pause(&mut self) {
        self.playing = false;
    }

    /// Clamp playback speed to the supported range.
    pub fn set_speed(&mut self, speed: f32) {
        self.speed = if speed.is_finite() {
            speed.clamp(*SPEED_RANGE.start(), *SPEED_RANGE.end())
        } else if speed.is_sign_negative() {
            *SPEED_RANGE.start()
        } else {
            *SPEED_RANGE.end()
        };
    }

    pub fn seek_to(&mut self, position: Duration) {
        self.position = position;
    }

    pub fn seek_by(&mut self, delta: Duration) {
        self.position = self.position.saturating_add(delta);
    }

    /// Advance by a platform-provided delta. Long gaps are treated as pauses.
    pub fn advance(&mut self, delta: Duration) {
        if self.playing && delta <= Self::MAX_FRAME_GAP {
            self.seek_by(delta.mul_f64(f64::from(self.speed)));
        }
    }
}

/// One character's action in a [`crate::scene::Scene`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CharacterAnimation {
    preset: AnimationPreset,
    loop_mode: LoopMode,
    /// The clock position at which the character shows `phase`.
    seed: Duration,
    phase: Duration,
}

impl CharacterAnimation {
    /// How long before the end of its cycle a finished [`LoopMode::Once`] animation is held.
    const TERMINAL_SAMPLE_OFFSET: Duration = Duration::from_millis(1);

    /// Play `preset` so that it shows `phase` when the clock is at `now`.
    pub(crate) fn starting_at(
        preset: AnimationPreset,
        phase: Duration,
        now: Duration,
        loop_mode: LoopMode,
    ) -> Self {
        Self {
            preset,
            loop_mode,
            seed: now,
            phase,
        }
    }

    /// The animation's preset.
    pub(crate) fn preset(&self) -> AnimationPreset {
        self.preset
    }

    /// The animation's loop mode.
    pub(crate) fn loop_mode(&self) -> LoopMode {
        self.loop_mode
    }

    /// Whether the animation has played its cycle and holds its last pose.
    pub(crate) fn is_finished(&self, time: Duration) -> bool {
        self.loop_mode == LoopMode::Once
            && time.saturating_sub(self.seed) >= self.preset.cycle_duration()
    }

    pub(crate) fn sample(&self, time: Duration) -> Posture {
        self.preset.sample(self.phase + self.elapsed(time))
    }

    /// How far the current repetition has been played when the clock is at `time`.
    fn elapsed(&self, time: Duration) -> Duration {
        let cycle = self.preset.cycle_duration();
        match self.loop_mode {
            // Before the seed, a repeating animation is somewhere in an earlier repetition.
            LoopMode::Loop => wrap(wrap(time, cycle) + cycle - wrap(self.seed, cycle), cycle),
            LoopMode::Once => time
                .saturating_sub(self.seed)
                .min(cycle - Self::TERMINAL_SAMPLE_OFFSET),
        }
    }

    /// Change the loop mode without a jump: a repeating animation ends with its current
    /// repetition, and a finished one starts over.
    pub(crate) fn set_loop_mode(&mut self, loop_mode: LoopMode, now: Duration) {
        let elapsed = if self.is_finished(now) {
            Duration::ZERO
        } else {
            self.elapsed(now)
        };
        if let Some(seed) = now.checked_sub(elapsed) {
            self.seed = seed;
        } else {
            // The repetition began before position zero.
            self.seed = now;
            self.phase += elapsed;
        }
        self.loop_mode = loop_mode;
    }
}

/// `time` modulo a non-zero `cycle`.
pub(crate) fn wrap(time: Duration, cycle: Duration) -> Duration {
    Duration::from_nanos((time.as_nanos() % cycle.as_nanos()) as u64)
}

/// The shortest duration that both non-zero durations divide. The preset cycles are multiples of
/// 100ms with a common multiple of 12s, so this stays far from overflowing.
pub(crate) fn least_common_multiple(a: Duration, b: Duration) -> Duration {
    let (mut gcd, mut rest) = (a.as_nanos(), b.as_nanos());
    while rest != 0 {
        (gcd, rest) = (rest, gcd % rest);
    }
    Duration::from_nanos((a.as_nanos() / gcd * b.as_nanos()) as u64)
}

/// Deterministic frame times for one offline animation cycle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AnimationSchedule {
    cycle: Duration,
    fps: u32,
    speed: f32,
    frame_count: u32,
}

impl AnimationSchedule {
    /// Schedule one cycle of a single preset.
    ///
    /// Return `None` when FPS or speed is outside the supported output range.
    pub fn new(preset: AnimationPreset, fps: u32, speed: f32) -> Option<Self> {
        Self::for_cycle(preset.cycle_duration(), fps, speed)
    }

    /// Schedule one cycle of any animation, such as a scene's common cycle.
    ///
    /// Return `None` when FPS or speed is outside the supported output range.
    pub fn for_cycle(cycle: Duration, fps: u32, speed: f32) -> Option<Self> {
        if !FPS_RANGE.contains(&fps) || !speed.is_finite() || !SPEED_RANGE.contains(&speed) {
            return None;
        }
        let frame_count = (cycle.as_secs_f64() / f64::from(speed) * f64::from(fps))
            .round()
            .max(1.0) as u32;
        Some(Self {
            cycle,
            fps,
            speed,
            frame_count,
        })
    }

    pub fn fps(&self) -> u32 {
        self.fps
    }

    pub fn speed(&self) -> f32 {
        self.speed
    }

    pub fn frame_count(&self) -> u32 {
        self.frame_count
    }

    pub fn duration(&self) -> Duration {
        Duration::from_secs_f64(self.cycle.as_secs_f64() / f64::from(self.speed))
    }

    pub fn sample_time(&self, frame_index: u32) -> Duration {
        debug_assert!(frame_index < self.frame_count);
        let nanos = self.cycle.as_nanos() * u128::from(frame_index) / u128::from(self.frame_count);
        Duration::from_nanos(nanos as u64)
    }
}

impl AnimationPreset {
    /// All built-in presets in the order used by interactive selectors.
    pub const ALL: [Self; 5] = [Self::Idle, Self::Walk, Self::Run, Self::Wave, Self::Fly];

    /// The canonical lower-case name, shared by `FromStr`, `Display`, and CLI parsing.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Walk => "walk",
            Self::Run => "run",
            Self::Wave => "wave",
            Self::Fly => "fly",
        }
    }

    /// The natural duration of one seamless animation cycle.
    pub const fn cycle_duration(self) -> Duration {
        match self {
            Self::Idle => Duration::from_secs(4),
            Self::Walk => Duration::from_secs(1),
            Self::Run => Duration::from_millis(600),
            Self::Wave => Duration::from_millis(1_200),
            Self::Fly => Duration::from_millis(1_500),
        }
    }

    /// The moment of the cycle that represents the action in a still image: the widest swing of
    /// Walk and Run, and the start of the other presets.
    pub const fn representative_time(self) -> Duration {
        match self {
            Self::Walk => Duration::from_millis(250),
            Self::Run => Duration::from_millis(150),
            Self::Idle | Self::Wave | Self::Fly => Duration::ZERO,
        }
    }

    /// Sample a complete posture. Time automatically wraps at the cycle duration.
    pub fn sample(self, time: Duration) -> Posture {
        let cycle_secs = self.cycle_duration().as_secs_f64();
        let phase = ((time.as_secs_f64() % cycle_secs) / cycle_secs) as f32 * TAU;
        let wave = phase.sin();

        match self {
            Self::Idle => Posture {
                cape_pitch: DefaultPostures::STAND.cape_pitch + (phase - 0.5).sin() * 2.0,
                elytra_pitch: DefaultPostures::STAND.elytra_pitch + wave * 1.0,
                elytra_roll: DefaultPostures::STAND.elytra_roll + wave * 1.5,
                head_yaw: wave * 2.5,
                head_pitch: (phase * 2.0).sin() * 1.25,
                left_arm_pitch: -wave * 1.5,
                right_arm_pitch: wave * 1.5,
                ..DefaultPostures::STAND
            },
            Self::Walk => Posture {
                cape_pitch: 14.0 + (phase - 0.65).sin() * 4.0,
                head_yaw: wave * 2.0,
                head_pitch: (phase * 2.0).sin() * 1.5,
                left_arm_roll: 4.0,
                left_arm_pitch: -wave * 35.0,
                right_arm_roll: 4.0,
                right_arm_pitch: wave * 35.0,
                left_leg_pitch: wave * 35.0,
                right_leg_pitch: -wave * 35.0,
                ..DefaultPostures::STAND
            },
            Self::Run => Posture {
                cape_pitch: 48.0 + (phase - 0.8).sin() * 8.0,
                body_pitch: -8.0,
                head_yaw: wave * 2.5,
                head_pitch: -4.0 + (phase * 2.0).sin() * 2.0,
                left_arm_roll: 0.0,
                left_arm_pitch: -wave * 70.0,
                right_arm_roll: 0.0,
                right_arm_pitch: wave * 70.0,
                left_leg_pitch: wave * 65.0,
                right_leg_pitch: -wave * 65.0,
                ..DefaultPostures::STAND
            },
            Self::Wave => Posture {
                cape_pitch: DefaultPostures::STAND.cape_pitch + (phase - 0.4).sin() * 1.5,
                head_yaw: -8.0 + wave * 3.0,
                head_pitch: (phase * 2.0).sin(),
                left_arm_roll: -28.0 + wave * 22.0,
                left_arm_pitch: 155.0 + (phase * 2.0).sin() * 5.0,
                ..DefaultPostures::STAND
            },
            Self::Fly => Posture {
                cape_pitch: 45.0 + (phase - 0.7).sin() * 5.0,
                body_pitch: -90.0,
                elytra_pitch: 20.0 + wave * 3.0,
                elytra_yaw: wave * 2.0,
                elytra_roll: 58.0 + (phase - 0.25).sin() * 7.0,
                head_yaw: wave * 2.0,
                head_pitch: 42.0 + (phase * 2.0).sin() * 2.0,
                left_arm_roll: 4.0 + wave * 2.0,
                left_arm_pitch: -8.0 + wave * 3.0,
                right_arm_roll: 4.0 + wave * 2.0,
                right_arm_pitch: -8.0 - wave * 3.0,
                left_leg_pitch: -5.0 + wave * 2.0,
                right_leg_pitch: -5.0 - wave * 2.0,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::character::Posture;
    use std::time::Duration;

    fn angles(posture: Posture) -> [f32; 13] {
        [
            posture.cape_pitch,
            posture.body_pitch,
            posture.elytra_pitch,
            posture.elytra_yaw,
            posture.elytra_roll,
            posture.head_yaw,
            posture.head_pitch,
            posture.left_arm_roll,
            posture.left_arm_pitch,
            posture.right_arm_roll,
            posture.right_arm_pitch,
            posture.left_leg_pitch,
            posture.right_leg_pitch,
        ]
    }

    fn assert_close(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() < 0.001,
            "expected {expected}, got {actual}"
        );
    }

    fn samples(preset: AnimationPreset) -> [Posture; 3] {
        let cycle = preset.cycle_duration();
        [
            preset.sample(Duration::ZERO),
            preset.sample(cycle / 4),
            preset.sample(cycle / 2),
        ]
    }

    #[test]
    fn sampling_a_full_cycle_returns_to_the_start() {
        for preset in AnimationPreset::ALL {
            let start = preset.sample(std::time::Duration::ZERO);
            let end = preset.sample(preset.cycle_duration());

            assert_eq!(start, end, "{preset:?} should loop continuously");
        }
    }

    #[test]
    fn key_cycle_samples_have_only_finite_angles() {
        for preset in AnimationPreset::ALL {
            let cycle = preset.cycle_duration();
            for time in [Duration::ZERO, cycle / 4, cycle / 2, cycle * 3 / 4, cycle] {
                assert!(
                    angles(preset.sample(time)).into_iter().all(f32::is_finite),
                    "{preset:?} has a non-finite angle at {time:?}"
                );
            }
        }
    }

    #[test]
    fn presets_match_their_defining_key_samples() {
        let [idle_start, idle_quarter, idle_half] = samples(AnimationPreset::Idle);
        for (sample, expected) in [idle_start, idle_quarter, idle_half]
            .into_iter()
            .zip([0.0, 2.5, 0.0])
        {
            assert_close(sample.head_yaw, expected);
        }
        assert_close(idle_start.cape_pitch, 9.841_149);
        assert_close(idle_quarter.cape_pitch, 12.555_165);
        assert_close(idle_half.cape_pitch, 11.758_851);

        let [walk_start, walk_quarter, walk_half] = samples(AnimationPreset::Walk);
        assert_close(walk_start.left_leg_pitch, 0.0);
        assert_close(walk_quarter.left_leg_pitch, 35.0);
        assert_close(walk_half.left_leg_pitch, 0.0);
        assert_close(walk_quarter.left_arm_pitch, -35.0);
        assert_close(walk_quarter.cape_pitch, 17.184_336);

        let [run_start, run_quarter, run_half] = samples(AnimationPreset::Run);
        for sample in [run_start, run_quarter, run_half] {
            assert_close(sample.body_pitch, -8.0);
        }
        assert_close(run_quarter.left_arm_pitch, -70.0);
        assert_close(run_quarter.left_leg_pitch, 65.0);
        assert_close(run_half.cape_pitch, 53.738_85);

        let [wave_start, wave_quarter, wave_half] = samples(AnimationPreset::Wave);
        assert_close(wave_start.left_arm_roll, -28.0);
        assert_close(wave_quarter.left_arm_roll, -6.0);
        assert_close(wave_half.left_arm_roll, -28.0);
        assert_close(wave_quarter.left_arm_pitch, 155.0);
        assert_close(wave_quarter.head_yaw, -5.0);

        let [fly_start, fly_quarter, fly_half] = samples(AnimationPreset::Fly);
        for sample in [fly_start, fly_quarter, fly_half] {
            assert_close(sample.body_pitch, -90.0);
        }
        assert_close(fly_start.elytra_pitch, 20.0);
        assert_close(fly_quarter.elytra_pitch, 23.0);
        assert_close(fly_half.elytra_pitch, 20.0);
        assert_close(fly_quarter.elytra_roll, 64.782_39);
    }

    #[test]
    fn symmetric_presets_store_the_same_arm_roll_for_both_arms() {
        // The renderer applies the left arm's roll negated (mirrored), so a symmetric pose
        // stores the same roll value on both arms.
        for preset in [
            AnimationPreset::Walk,
            AnimationPreset::Run,
            AnimationPreset::Fly,
        ] {
            for fraction in 0..4 {
                let posture = preset.sample(preset.cycle_duration() * fraction / 4);
                assert_eq!(
                    posture.left_arm_roll, posture.right_arm_roll,
                    "{preset:?} should roll both arms the same way in model space"
                );
            }
        }
    }

    #[test]
    fn default_locomotion_postures_match_the_preset_roll() {
        for (preset, posture) in [
            (AnimationPreset::Walk, DefaultPostures::WALKING),
            (AnimationPreset::Run, DefaultPostures::RUNNING),
        ] {
            let sampled = preset.sample(Duration::ZERO);
            assert_eq!(sampled.left_arm_roll, posture.left_arm_roll, "{preset:?}");
            assert_eq!(sampled.right_arm_roll, posture.right_arm_roll, "{preset:?}");
        }
    }

    #[test]
    fn locomotion_swings_opposite_limbs_out_of_phase() {
        for preset in [AnimationPreset::Walk, AnimationPreset::Run] {
            let posture = preset.sample(preset.cycle_duration() / 4);

            assert!(posture.left_arm_pitch < 0.0);
            assert!(posture.right_arm_pitch > 0.0);
            assert!(posture.left_leg_pitch > 0.0);
            assert!(posture.right_leg_pitch < 0.0);
            assert_eq!(posture.left_arm_pitch, -posture.right_arm_pitch);
            assert_eq!(posture.left_leg_pitch, -posture.right_leg_pitch);
        }
    }

    #[test]
    fn presets_expose_their_natural_cycle_durations() {
        assert_eq!(
            AnimationPreset::Idle.cycle_duration(),
            Duration::from_secs(4)
        );
        assert_eq!(
            AnimationPreset::Walk.cycle_duration(),
            Duration::from_secs(1)
        );
        assert_eq!(
            AnimationPreset::Run.cycle_duration(),
            Duration::from_millis(600)
        );
        assert_eq!(
            AnimationPreset::Wave.cycle_duration(),
            Duration::from_millis(1_200)
        );
        assert_eq!(
            AnimationPreset::Fly.cycle_duration(),
            Duration::from_millis(1_500)
        );
    }

    #[test]
    fn wave_and_fly_keep_their_defining_baselines_through_the_cycle() {
        for fraction in 0..4 {
            let wave =
                AnimationPreset::Wave.sample(AnimationPreset::Wave.cycle_duration() * fraction / 4);
            assert!(wave.left_arm_pitch > 140.0);
            assert_eq!(wave.right_arm_pitch, 0.0);

            let fly =
                AnimationPreset::Fly.sample(AnimationPreset::Fly.cycle_duration() * fraction / 4);
            assert_eq!(fly.body_pitch, -90.0);
            assert!(fly.elytra_roll > 45.0);
        }
    }

    #[test]
    fn clock_scales_time_and_ignores_long_gaps() {
        let millis = Duration::from_millis;
        let mut clock = AnimationClock::new();
        clock.advance(millis(100));
        assert_eq!(clock.position(), Duration::ZERO, "a paused clock stands");

        clock.play();
        clock.advance(millis(100));
        assert_eq!(clock.position(), millis(100));
        clock.set_speed(2.0);
        clock.advance(millis(250));
        assert_eq!(clock.position(), millis(600));
        clock.advance(millis(251));
        assert_eq!(clock.position(), millis(600));

        for (speed, expected) in [(0.0, 0.25), (9.0, 4.0), (f32::NEG_INFINITY, 0.25)] {
            clock.set_speed(speed);
            assert_eq!(clock.speed(), expected);
        }
    }

    #[test]
    fn animation_schedule_validates_and_samples_one_cycle() {
        assert!(AnimationSchedule::new(AnimationPreset::Walk, 0, 1.0).is_none());
        assert!(AnimationSchedule::new(AnimationPreset::Walk, 30, f32::NAN).is_none());

        let schedule = AnimationSchedule::new(AnimationPreset::Walk, 30, 2.0).unwrap();
        assert_eq!(schedule.frame_count(), 15);
        assert_eq!(schedule.duration(), Duration::from_millis(500));
        assert_eq!(schedule.sample_time(0), Duration::ZERO);
        assert!(schedule.sample_time(14) < AnimationPreset::Walk.cycle_duration());
    }

    #[test]
    fn preset_names_parse_in_any_case_and_reject_old_names() {
        for (name, preset) in ["idle", "walk", "Run", "WAVE", "fly"]
            .into_iter()
            .zip(AnimationPreset::ALL)
        {
            assert_eq!(name.parse(), Ok(preset));
        }
        let error = "walking".parse::<AnimationPreset>().unwrap_err();
        assert!(error.to_string().contains("'walking'"), "{error}");
    }
}
