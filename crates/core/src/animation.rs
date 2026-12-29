//! Procedural posture animation: stateless presets, and playback for the characters of a scene.

use crate::character::{DefaultPostures, Posture};
use crate::limits::{FPS_RANGE, SPEED_RANGE};
use std::f32::consts::TAU;
use std::fmt;
use std::str::FromStr;
use std::time::Duration;

/// A built-in seamless procedural animation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize, schemars::JsonSchema)
)]
#[cfg_attr(feature = "serde", serde(rename_all = "kebab-case"))]
pub enum AnimationPreset {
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

/// The playback position that all characters of a [`SceneAnimation`] share.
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
    fn new() -> Self {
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

/// One character's action in a [`SceneAnimation`].
#[derive(Clone, Copy, Debug, PartialEq)]
struct CharacterAnimation {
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
    fn starting_at(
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

    /// Whether the animation has played its cycle and holds its last pose.
    fn is_finished(&self, time: Duration) -> bool {
        self.loop_mode == LoopMode::Once
            && time.saturating_sub(self.seed) >= self.preset.cycle_duration()
    }

    fn sample(&self, time: Duration) -> Posture {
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
    fn set_loop_mode(&mut self, loop_mode: LoopMode, now: Duration) {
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

/// The animations of a scene: one shared [`AnimationClock`] and, per character, a preset with its
/// own start and [`LoopMode`].
///
/// Characters are addressed by index, in the order of the scene's characters. Changing one never
/// affects the clock or the others.
#[derive(Clone, Debug, PartialEq)]
pub struct SceneAnimation {
    clock: AnimationClock,
    characters: Vec<CharacterAnimation>,
}

impl SceneAnimation {
    /// Create a paused animation with every character looping from the representative frame of
    /// its preset.
    pub fn new(presets: impl IntoIterator<Item = AnimationPreset>) -> Self {
        let mut animation = Self {
            clock: AnimationClock::new(),
            characters: Vec::new(),
        };
        for preset in presets {
            animation.push(preset, LoopMode::Loop);
        }
        animation
    }

    pub fn clock(&self) -> &AnimationClock {
        &self.clock
    }

    pub fn clock_mut(&mut self) -> &mut AnimationClock {
        &mut self.clock
    }

    /// The common cycle: the shortest time after which every looping character is back at its
    /// starting pose, and every other one has finished. Offline output of one cycle is therefore
    /// seamless when all characters loop.
    ///
    /// Without characters, this is the cycle of [`AnimationPreset::Idle`].
    pub fn cycle_duration(&self) -> Duration {
        self.characters
            .iter()
            .map(|character| character.preset.cycle_duration())
            .reduce(least_common_multiple)
            .unwrap_or(AnimationPreset::Idle.cycle_duration())
    }

    /// Move the clock back. If it would pass position zero, it goes on from the end of the common
    /// cycle, where every pose is the same, or stops at zero unless all characters loop.
    pub fn seek_back(&mut self, delta: Duration) {
        let position = self.clock.position;
        let all_loop = self
            .characters
            .iter()
            .all(|character| character.loop_mode == LoopMode::Loop);
        self.clock.seek_to(match position.checked_sub(delta) {
            Some(target) => target,
            None if all_loop => {
                let cycle = self.cycle_duration();
                wrap(wrap(position, cycle) + cycle - wrap(delta, cycle), cycle)
            }
            None => Duration::ZERO,
        });
    }

    /// Whether every character has finished. A looping character never does, and a scene without
    /// characters is not finished either. The clock keeps running; stopping it is up to the
    /// caller.
    pub fn is_finished(&self) -> bool {
        !self.characters.is_empty()
            && self
                .characters
                .iter()
                .all(|character| character.is_finished(self.clock.position))
    }

    /// The preset of the character at `index`, or `None` if there is no such character.
    pub fn preset(&self, index: usize) -> Option<AnimationPreset> {
        self.characters.get(index).map(|character| character.preset)
    }

    /// Add a character that currently shows the representative frame of `preset`.
    pub fn push(&mut self, preset: AnimationPreset, loop_mode: LoopMode) {
        self.characters.push(CharacterAnimation::starting_at(
            preset,
            preset.representative_time(),
            self.clock.position,
            loop_mode,
        ));
    }

    /// Remove the character at `index`.
    ///
    /// # Panics
    ///
    /// Panics if there is no character at `index`.
    pub fn remove(&mut self, index: usize) {
        self.characters.remove(index);
    }

    /// Remove all characters. The clock stays as it is.
    pub fn clear(&mut self) {
        self.characters.clear();
    }

    /// Switch the character at `index` to `preset`, starting at `phase` now. It keeps its loop
    /// mode.
    ///
    /// # Panics
    ///
    /// Panics if there is no character at `index`.
    pub fn switch(&mut self, index: usize, preset: AnimationPreset, phase: Duration) {
        let character = &mut self.characters[index];
        *character = CharacterAnimation::starting_at(
            preset,
            phase,
            self.clock.position,
            character.loop_mode,
        );
    }

    /// Choose whether the character at `index` repeats its animation. Its pose does not jump: a
    /// repeating animation ends with its current repetition, and a finished one starts over.
    ///
    /// # Panics
    ///
    /// Panics if there is no character at `index`.
    pub fn set_loop_mode(&mut self, index: usize, loop_mode: LoopMode) {
        self.characters[index].set_loop_mode(loop_mode, self.clock.position);
    }

    /// Every character's posture at the clock's current position.
    pub fn postures(&self) -> impl Iterator<Item = Posture> + '_ {
        self.postures_at(self.clock.position)
    }

    /// Every character's posture at an explicit clock position.
    pub fn postures_at(&self, time: Duration) -> impl Iterator<Item = Posture> + '_ {
        self.characters
            .iter()
            .map(move |character| character.sample(time))
    }
}

/// `time` modulo a non-zero `cycle`.
fn wrap(time: Duration, cycle: Duration) -> Duration {
    Duration::from_nanos((time.as_nanos() % cycle.as_nanos()) as u64)
}

/// The shortest duration that both non-zero durations divide. The preset cycles are multiples of
/// 100ms with a common multiple of 12s, so this stays far from overflowing.
fn least_common_multiple(a: Duration, b: Duration) -> Duration {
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

    /// Schedule one cycle of any animation, such as [`SceneAnimation`]'s common cycle.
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
        let mut animation = SceneAnimation::new([AnimationPreset::Walk]);
        let clock = animation.clock_mut();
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
    fn schedule_for_a_common_cycle_covers_every_preset() {
        let animation = SceneAnimation::new([AnimationPreset::Walk, AnimationPreset::Run]);
        let schedule = AnimationSchedule::for_cycle(animation.cycle_duration(), 30, 1.0).unwrap();
        assert_eq!(schedule.duration(), Duration::from_secs(3));
        assert_eq!(schedule.frame_count(), 90);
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

    fn postures(animation: &SceneAnimation) -> Vec<Posture> {
        animation.postures().collect()
    }

    #[test]
    fn scene_animation_starts_paused_at_every_representative_frame() {
        let animation = SceneAnimation::new(AnimationPreset::ALL);
        assert!(!animation.clock().is_playing());
        assert_eq!(animation.clock().position(), Duration::ZERO);
        let expected =
            AnimationPreset::ALL.map(|preset| preset.sample(preset.representative_time()));
        assert_eq!(postures(&animation), expected);
    }

    #[test]
    fn scene_animation_samples_each_character_on_the_shared_clock() {
        let mut animation = SceneAnimation::new([AnimationPreset::Walk, AnimationPreset::Wave]);
        animation.clock_mut().play();
        animation.clock_mut().set_speed(2.0);
        animation.clock_mut().advance(Duration::from_millis(50));

        assert_eq!(
            postures(&animation),
            [
                AnimationPreset::Walk.sample(Duration::from_millis(350)),
                AnimationPreset::Wave.sample(Duration::from_millis(100)),
            ]
        );
    }

    #[test]
    fn scene_animation_loops_seamlessly_after_the_common_cycle() {
        for (presets, seconds) in [
            (vec![AnimationPreset::Walk], 1),
            (vec![AnimationPreset::Walk, AnimationPreset::Run], 3),
            (AnimationPreset::ALL.to_vec(), 12),
        ] {
            let mut animation = SceneAnimation::new(presets);
            let start = postures(&animation);
            assert_eq!(animation.cycle_duration(), Duration::from_secs(seconds));

            animation
                .clock_mut()
                .seek_to(Duration::from_secs(seconds) * 1_000);
            assert_eq!(postures(&animation), start);
            assert!(!animation.is_finished());
        }
    }

    #[test]
    fn added_character_starts_at_its_representative_frame_while_others_keep_moving() {
        let mut animation = SceneAnimation::new([AnimationPreset::Idle]);
        animation.clock_mut().seek_to(Duration::from_millis(3_700));
        let idle = postures(&animation)[0];

        animation.push(AnimationPreset::Run, LoopMode::Loop);

        let run = AnimationPreset::Run;
        assert_eq!(animation.preset(1), Some(run));
        assert_eq!(
            postures(&animation),
            [idle, run.sample(run.representative_time())]
        );
    }

    #[test]
    fn switching_a_preset_affects_neither_the_clock_nor_the_other_characters() {
        let millis = Duration::from_millis;
        let mut animation = SceneAnimation::new([AnimationPreset::Walk, AnimationPreset::Idle]);
        animation.clock_mut().play();
        animation.clock_mut().seek_to(millis(5_700));
        let clock = *animation.clock();
        let untouched = animation.clone();

        animation.switch(0, AnimationPreset::Fly, millis(100));

        assert_eq!(*animation.clock(), clock);
        assert_eq!(animation.preset(0), Some(AnimationPreset::Fly));
        assert_eq!(
            postures(&animation)[0],
            AnimationPreset::Fly.sample(millis(100))
        );
        for time in [0, 5_700, 6_200, 20_000].map(millis) {
            assert_eq!(
                animation.postures_at(time).nth(1),
                untouched.postures_at(time).nth(1)
            );
        }
        assert_eq!(
            animation.postures_at(millis(6_200)).next(),
            Some(AnimationPreset::Fly.sample(millis(600)))
        );
        assert_eq!(
            animation.postures_at(millis(5_300)).next(),
            Some(AnimationPreset::Fly.sample(millis(1_200))),
            "a looping character continues backwards past its start"
        );
    }

    #[test]
    fn one_shot_character_holds_its_last_pose_until_the_clock_moves_back() {
        let millis = Duration::from_millis;
        let (walk, idle) = (AnimationPreset::Walk, AnimationPreset::Idle);
        let mut animation = SceneAnimation::new([walk, idle]);
        animation.clock_mut().seek_to(millis(2_000));
        animation.switch(0, walk, Duration::ZERO);
        animation.set_loop_mode(0, LoopMode::Once);
        let walk_at = |time| animation.postures_at(millis(time)).next().unwrap();

        let last = walk.sample(millis(999));
        assert_ne!(last, walk.sample(Duration::ZERO));
        assert_eq!(walk_at(2_600), walk.sample(millis(600)));
        for frozen in [3_000, 3_400, 90_000] {
            assert_eq!(walk_at(frozen), last);
        }
        assert_eq!(walk_at(2_600), walk.sample(millis(600)));
        assert_eq!(
            walk_at(1_000),
            walk.sample(Duration::ZERO),
            "not started yet"
        );

        // The other character goes on.
        assert_eq!(
            animation.postures_at(millis(7_000)).nth(1),
            Some(idle.sample(millis(3_000)))
        );
    }

    #[test]
    fn one_shot_playback_is_finished_once_every_character_is() {
        let mut animation = SceneAnimation::new([AnimationPreset::Walk, AnimationPreset::Wave]);
        animation.clock_mut().play();
        animation.set_loop_mode(0, LoopMode::Once);
        animation.clock_mut().seek_to(Duration::from_secs(60));
        assert!(!animation.is_finished(), "a looping character never ends");

        animation.clock_mut().seek_to(Duration::ZERO);
        animation.set_loop_mode(1, LoopMode::Once);
        animation.clock_mut().seek_to(Duration::from_millis(1_199));
        assert!(!animation.is_finished());
        animation.clock_mut().seek_to(Duration::from_millis(1_200));
        assert!(animation.is_finished());
        assert!(
            animation.clock().is_playing(),
            "stopping is up to the caller"
        );

        animation.switch(0, AnimationPreset::Run, Duration::ZERO);
        assert!(!animation.is_finished(), "a switched character plays again");
    }

    #[test]
    fn changing_the_loop_mode_does_not_move_the_character() {
        let millis = Duration::from_millis;
        let walk = AnimationPreset::Walk;
        let mut animation = SceneAnimation::new([walk]);
        animation.clock_mut().seek_to(millis(7_300));
        let pose = postures(&animation);

        // The current repetition is played to its end, 700ms from now.
        animation.set_loop_mode(0, LoopMode::Once);
        assert_eq!(postures(&animation), pose);
        animation.clock_mut().seek_to(millis(7_999));
        assert!(!animation.is_finished());
        animation.clock_mut().seek_to(millis(8_400));
        assert!(animation.is_finished());

        // A repetition that began before position zero is also kept.
        let mut early = SceneAnimation::new([AnimationPreset::Idle]);
        early.clock_mut().seek_to(millis(500));
        early.switch(0, walk, Duration::ZERO);
        early.clock_mut().seek_to(millis(300));
        early.set_loop_mode(0, LoopMode::Once);
        assert_eq!(postures(&early), [walk.sample(millis(800))]);

        // Looping again starts over instead of jumping to where it would have been.
        animation.set_loop_mode(0, LoopMode::Loop);
        assert_eq!(
            postures(&animation),
            [walk.sample(walk.representative_time())]
        );
    }

    #[test]
    fn seeking_back_wraps_before_the_start_only_while_every_character_loops() {
        let millis = Duration::from_millis;
        let walk = AnimationPreset::Walk;
        let mut animation = SceneAnimation::new([walk]);
        animation.seek_back(millis(100));
        assert_eq!(animation.clock().position(), millis(900));
        assert_eq!(postures(&animation), [walk.sample(millis(150))]);
        animation.seek_back(millis(300));
        assert_eq!(animation.clock().position(), millis(600));

        animation.set_loop_mode(0, LoopMode::Once);
        animation.seek_back(millis(700));
        assert_eq!(animation.clock().position(), Duration::ZERO);
    }

    #[test]
    fn removing_characters_updates_the_cycle_without_moving_the_others() {
        let mut animation = SceneAnimation::new([AnimationPreset::Fly, AnimationPreset::Walk]);
        animation.clock_mut().seek_to(Duration::from_millis(3_400));
        assert_eq!(animation.cycle_duration(), Duration::from_secs(3));
        let walk = postures(&animation)[1];

        animation.remove(0);
        assert_eq!(animation.cycle_duration(), Duration::from_secs(1));
        assert_eq!(postures(&animation), [walk]);

        animation.push(AnimationPreset::Fly, LoopMode::Loop);
        animation.clear();
        assert_eq!(
            animation.cycle_duration(),
            AnimationPreset::Idle.cycle_duration()
        );
    }

    #[test]
    fn added_character_can_play_once() {
        let mut animation = SceneAnimation::new([AnimationPreset::Walk]);
        animation.push(AnimationPreset::Walk, LoopMode::Once);
        let start = postures(&animation);
        assert_eq!(start[0], start[1]);

        // Walk's cycle takes one second.
        let at = |millis| -> Vec<Posture> {
            animation
                .postures_at(Duration::from_millis(millis))
                .collect()
        };
        let (finished, later) = (at(1_000), at(1_250));
        assert_ne!(finished[0], later[0]);
        assert_eq!(finished[1], later[1]);
    }

    #[test]
    fn clock_of_an_empty_scene_can_be_operated() {
        let mut animation = SceneAnimation::new([]);
        animation.clock_mut().play();
        animation.clock_mut().set_speed(2.0);
        animation.clock_mut().advance(Duration::from_millis(100));
        animation.seek_back(Duration::from_millis(50));
        assert_eq!(animation.clock().position(), Duration::from_millis(150));
        assert_eq!(animation.postures().count(), 0);
        assert!(!animation.is_finished());

        animation.push(AnimationPreset::Walk, LoopMode::Loop);
        assert_eq!(
            postures(&animation),
            [AnimationPreset::Walk.sample(AnimationPreset::Walk.representative_time())]
        );
    }
}
