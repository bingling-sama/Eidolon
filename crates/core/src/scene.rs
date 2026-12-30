use std::fmt;
use std::str::FromStr;
use std::time::Duration;

use crate::animation::{
    least_common_multiple, wrap, AnimationClock, AnimationPreset, CharacterAnimation, LoopMode,
};
use crate::background::Background;
use crate::camera::Camera;
use crate::character::{Character, Posture};
use crate::error::EidolonError;
use crate::limits::ZOOM_RANGE;

/// A stable, monotonically increasing, never-reused identifier for a character in a [`Scene`].
///
/// IDs are opaque: callers must not interpret them as indices into the scene's storage. Removing a
/// character never makes its ID available again; the next added character gets a fresh, larger ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CharacterId(u64);

impl CharacterId {
    /// Reconstruct an ID from its numeric representation.
    ///
    /// Intended for round-tripping an ID across a serialization boundary; prefer obtaining IDs
    /// from [`Scene::add_character`].
    pub const fn from_raw(raw: u64) -> Self {
        Self(raw)
    }

    /// The numeric representation of this ID.
    pub const fn raw(self) -> u64 {
        self.0
    }
}

impl fmt::Display for CharacterId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// A string did not name a [`CharacterId`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidCharacterId;

impl fmt::Display for InvalidCharacterId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("expected a non-negative integer character id")
    }
}

impl std::error::Error for InvalidCharacterId {}

impl FromStr for CharacterId {
    type Err = InvalidCharacterId;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        value
            .parse::<u64>()
            .map(Self)
            .map_err(|_| InvalidCharacterId)
    }
}

/// A character bound to the animation that drives it, addressed by a stable [`CharacterId`].
///
/// Keeping the [`Character`] and its [`CharacterAnimation`] in one place removes the parallel-array
/// coupling where callers had to keep a `Scene` and a `SceneAnimation` in the same order.
#[derive(Clone, Debug)]
pub struct SceneEntry {
    id: CharacterId,
    character: Character,
    animation: CharacterAnimation,
}

impl SceneEntry {
    /// The stable ID of this character.
    pub fn id(&self) -> CharacterId {
        self.id
    }

    /// The character.
    pub fn character(&self) -> &Character {
        &self.character
    }

    /// The character, mutably.
    pub fn character_mut(&mut self) -> &mut Character {
        &mut self.character
    }
}

/// A 3D scene containing multiple characters (each with its own animation), a shared clock, a
/// shared camera, and an optional background.
#[derive(Clone, Debug)]
pub struct Scene {
    entries: Vec<SceneEntry>,
    next_id: u64,
    /// Shared orbit camera.
    pub camera: Camera,
    /// Optional background (solid color, 2D image, or panorama). `None` keeps the
    /// renderer-wide backdrop clear color.
    pub background: Option<Background>,
    clock: AnimationClock,
}

impl Scene {
    pub fn new(camera: Camera) -> Self {
        Self {
            entries: Vec::new(),
            next_id: 0,
            camera,
            background: None,
            clock: AnimationClock::new(),
        }
    }

    pub fn with_characters(characters: Vec<Character>, camera: Camera) -> Self {
        Self::with_characters_and_background(characters, camera, None)
    }

    pub fn with_characters_and_background(
        characters: Vec<Character>,
        camera: Camera,
        background: Option<Background>,
    ) -> Self {
        let mut scene = Self::new(camera);
        scene.background = background;
        for character in characters {
            scene.add_character(character);
        }
        scene
    }

    /// Add a character playing the idle preset from its representative frame, and return its
    /// stable, never-reused [`CharacterId`].
    pub fn add_character(&mut self, character: Character) -> CharacterId {
        let id = CharacterId(self.next_id);
        self.next_id += 1;
        self.entries.push(SceneEntry {
            id,
            character,
            animation: CharacterAnimation::starting_at(
                AnimationPreset::Idle,
                AnimationPreset::Idle.representative_time(),
                self.clock.position(),
                LoopMode::Loop,
            ),
        });
        id
    }

    /// Remove the character `id`, returning it. Fails with [`EidolonError::NotFound`] if no
    /// character has that ID.
    pub fn remove_character(&mut self, id: CharacterId) -> Result<Character, EidolonError> {
        let index = self.index_of(id)?;
        Ok(self.entries.remove(index).character)
    }

    /// Borrow the character `id`, or fail with [`EidolonError::NotFound`].
    pub fn get(&self, id: CharacterId) -> Result<&Character, EidolonError> {
        Ok(&self.entries[self.index_of(id)?].character)
    }

    /// Mutably borrow the character `id`, or fail with [`EidolonError::NotFound`].
    pub fn get_mut(&mut self, id: CharacterId) -> Result<&mut Character, EidolonError> {
        let index = self.index_of(id)?;
        Ok(&mut self.entries[index].character)
    }

    fn index_of(&self, id: CharacterId) -> Result<usize, EidolonError> {
        self.entries
            .iter()
            .position(|entry| entry.id == id)
            .ok_or_else(|| EidolonError::not_found(format!("character {id}")))
    }

    fn entry_mut(&mut self, id: CharacterId) -> Result<&mut SceneEntry, EidolonError> {
        let index = self.index_of(id)?;
        Ok(&mut self.entries[index])
    }

    /// The number of characters in the scene.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the scene has no characters.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Iterate over the entries, in insertion order.
    pub fn iter(&self) -> impl Iterator<Item = &SceneEntry> {
        self.entries.iter()
    }

    /// Iterate over the characters, in insertion order.
    pub fn characters(&self) -> impl Iterator<Item = &Character> {
        self.entries.iter().map(SceneEntry::character)
    }

    /// Iterate over the character IDs, in insertion order.
    pub fn ids(&self) -> impl Iterator<Item = CharacterId> + '_ {
        self.entries.iter().map(SceneEntry::id)
    }

    /// Switch the character `id` to `preset`, starting at `phase` now. It keeps its loop mode.
    ///
    /// Fails with [`EidolonError::NotFound`] if no character has that ID.
    pub fn switch(
        &mut self,
        id: CharacterId,
        preset: AnimationPreset,
        phase: Duration,
    ) -> Result<(), EidolonError> {
        let now = self.clock.position();
        let entry = self.entry_mut(id)?;
        let loop_mode = entry.animation.loop_mode();
        entry.animation = CharacterAnimation::starting_at(preset, phase, now, loop_mode);
        Ok(())
    }

    /// Choose whether the character `id` repeats its animation. Its pose does not jump.
    ///
    /// Fails with [`EidolonError::NotFound`] if no character has that ID.
    pub fn set_loop_mode(
        &mut self,
        id: CharacterId,
        loop_mode: LoopMode,
    ) -> Result<(), EidolonError> {
        let now = self.clock.position();
        self.entry_mut(id)?.animation.set_loop_mode(loop_mode, now);
        Ok(())
    }

    /// The preset currently driving `id`, or [`EidolonError::NotFound`].
    pub fn preset(&self, id: CharacterId) -> Result<AnimationPreset, EidolonError> {
        Ok(self.entries[self.index_of(id)?].animation.preset())
    }

    /// The loop mode currently set for `id`, or [`EidolonError::NotFound`].
    pub fn loop_mode(&self, id: CharacterId) -> Result<LoopMode, EidolonError> {
        Ok(self.entries[self.index_of(id)?].animation.loop_mode())
    }

    /// The shared animation clock.
    pub fn clock(&self) -> &AnimationClock {
        &self.clock
    }

    /// Mutable access to the shared animation clock.
    pub fn clock_mut(&mut self) -> &mut AnimationClock {
        &mut self.clock
    }

    /// The common cycle: the shortest time after which every looping character is back at its
    /// starting pose, and every other one has finished. Offline output of one cycle is therefore
    /// seamless when all characters loop.
    ///
    /// Without characters, this is the cycle of [`AnimationPreset::Idle`].
    pub fn cycle_duration(&self) -> Duration {
        self.entries
            .iter()
            .map(|entry| entry.animation.preset().cycle_duration())
            .reduce(least_common_multiple)
            .unwrap_or(AnimationPreset::Idle.cycle_duration())
    }

    /// Move the clock back. If it would pass position zero, it goes on from the end of the common
    /// cycle, where every pose is the same, or stops at zero unless all characters loop.
    pub fn seek_back(&mut self, delta: Duration) {
        let position = self.clock.position();
        let all_loop = self
            .entries
            .iter()
            .all(|entry| entry.animation.loop_mode() == LoopMode::Loop);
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
    /// characters is not finished either. The clock keeps running; stopping it is up to the caller.
    pub fn is_finished(&self) -> bool {
        !self.entries.is_empty()
            && self
                .entries
                .iter()
                .all(|entry| entry.animation.is_finished(self.clock.position()))
    }

    /// Every character's posture at the clock's current position.
    pub fn postures(&self) -> impl Iterator<Item = Posture> + '_ {
        self.postures_at(self.clock.position())
    }

    /// Every character's posture at an explicit clock position.
    pub fn postures_at(&self, time: Duration) -> impl Iterator<Item = Posture> + '_ {
        self.entries
            .iter()
            .map(move |entry| entry.animation.sample(time))
    }

    /// Sample each character's animation at the current clock position and write the resulting
    /// posture back onto the character, so a later render sees the animated pose.
    pub fn apply_animation(&mut self) {
        let time = self.clock.position();
        for entry in &mut self.entries {
            entry.character.posture = entry.animation.sample(time);
        }
    }

    /// Compute the world-space axis-aligned bounding box enclosing all characters in the scene.
    pub fn compute_bounding_box(&self) -> ([f32; 3], [f32; 3]) {
        if self.entries.is_empty() {
            return ([-0.5, 0.0, -0.5], [0.5, 2.0, 0.5]);
        }

        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut min_z = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        let mut max_z = f32::NEG_INFINITY;

        for entry in &self.entries {
            let character = &entry.character;
            let pos = character.position;
            // The collision box (1.8 tall, 0.5 half-width) understates the
            // rendered silhouette: front faces sit ~0.25 units toward the
            // camera, and the hat/jacket outer layer extends the mesh to
            // roughly 2.17 tall and 0.55 half-width. Pad both so auto-framing
            // leaves a real margin instead of clipping sleeves and hats.
            let height = if character.nametag.is_some() {
                2.7
            } else {
                2.2
            };
            let radius = 0.6;

            min_x = min_x.min(pos[0] - radius);
            max_x = max_x.max(pos[0] + radius);
            min_y = min_y.min(pos[1]);
            max_y = max_y.max(pos[1] + height);
            min_z = min_z.min(pos[2] - radius);
            max_z = max_z.max(pos[2] + radius);
        }

        ([min_x, min_y, min_z], [max_x, max_y, max_z])
    }

    /// Automatically adjust camera zoom/scale and center target to frame all characters.
    pub fn auto_frame_camera(&mut self, fov_deg: f32, aspect_ratio: f32) {
        let (min, max) = self.compute_bounding_box();
        let center_x = (min[0] + max[0]) * 0.5;
        let center_y = (min[1] + max[1]) * 0.5;
        let center_z = (min[2] + max[2]) * 0.5;
        self.camera.target = [center_x, center_y, center_z];

        let extent_x = (max[0] - min[0]) * 0.5;
        let extent_y = (max[1] - min[1]) * 0.5;
        let extent_z = (max[2] - min[2]) * 0.5;
        let radius = extent_x.max(extent_y).max(extent_z).max(0.5);

        let half_fovy = (fov_deg.max(1.0) * 0.5).to_radians();
        let half_fovx = (half_fovy.tan() * aspect_ratio.max(0.01)).atan();
        let limiting_half_fov = half_fovy.min(half_fovx);

        let required_dist = radius / limiting_half_fov.sin();
        let base_dist = 4.0;
        let scale = (base_dist / required_dist).clamp(*ZOOM_RANGE.start(), *ZOOM_RANGE.end());
        self.camera.zoom = scale;
    }
}

impl Default for Scene {
    fn default() -> Self {
        Self::new(Camera::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::animation::AnimationSchedule;

    fn millis(millis: u64) -> Duration {
        Duration::from_millis(millis)
    }

    fn character() -> Character {
        Character::empty_for_test()
    }

    fn scene_from_presets(presets: impl IntoIterator<Item = AnimationPreset>) -> Scene {
        let mut scene = Scene::default();
        for preset in presets {
            let id = scene.add_character(character());
            scene
                .switch(id, preset, preset.representative_time())
                .unwrap();
        }
        scene
    }

    fn postures(scene: &Scene) -> Vec<Posture> {
        scene.postures().collect()
    }

    #[test]
    fn character_id_displays_parses_and_is_never_reused() {
        let mut scene = Scene::default();
        let a = scene.add_character(character());
        let b = scene.add_character(character());
        let c = scene.add_character(character());
        assert_eq!((a.raw(), b.raw(), c.raw()), (0, 1, 2));

        scene.remove_character(b).unwrap();
        // The freed ID is not handed out again.
        assert_eq!(scene.add_character(character()), CharacterId::from_raw(3));
        assert_eq!(
            scene.ids().collect::<Vec<_>>(),
            [a, c, CharacterId::from_raw(3)]
        );

        assert_eq!(a.to_string(), "0");
        assert_eq!("3".parse(), Ok(CharacterId::from_raw(3)));
        assert!("x".parse::<CharacterId>().is_err());
        assert!("-1".parse::<CharacterId>().is_err());
    }

    #[test]
    fn scene_new_and_with_characters() {
        let cam = Camera {
            yaw: 195.0,
            pitch: 80.0,
            zoom: 1.2,
            target: [0.0, 1.0, 0.0],
            projection: Default::default(),
        };
        let scene = Scene::new(cam);
        assert_eq!(scene.len(), 0);
        assert_eq!(scene.camera.yaw, 195.0);

        let scene2 = Scene::with_characters(vec![character(), character()], cam);
        assert_eq!(scene2.len(), 2);
    }

    #[test]
    fn id_based_add_remove_get_and_mutation() {
        let mut scene = Scene::default();
        let id = scene.add_character(character());
        assert_eq!(scene.len(), 1);

        scene.get_mut(id).unwrap().nametag = Some("first".into());
        assert_eq!(scene.get(id).unwrap().nametag.as_deref(), Some("first"));

        let removed = scene.remove_character(id).unwrap();
        assert_eq!(removed.nametag.as_deref(), Some("first"));
        assert!(scene.is_empty());

        // Every ID-based operation on a missing ID reports NotFound.
        let missing = CharacterId::from_raw(9_999);
        assert!(matches!(
            scene.remove_character(missing),
            Err(EidolonError::NotFound(_))
        ));
        assert!(matches!(scene.get(missing), Err(EidolonError::NotFound(_))));
        assert!(matches!(
            scene.get_mut(missing),
            Err(EidolonError::NotFound(_))
        ));
        assert!(matches!(
            scene.switch(missing, AnimationPreset::Walk, Duration::ZERO),
            Err(EidolonError::NotFound(_))
        ));
        assert!(matches!(
            scene.set_loop_mode(missing, LoopMode::Once),
            Err(EidolonError::NotFound(_))
        ));
        assert!(matches!(
            scene.preset(missing),
            Err(EidolonError::NotFound(_))
        ));
    }

    #[test]
    fn switch_and_loop_mode_are_per_character() {
        let mut scene = scene_from_presets([AnimationPreset::Walk, AnimationPreset::Idle]);
        let (walk, idle) = (AnimationPreset::Walk, AnimationPreset::Idle);
        let ids: Vec<_> = scene.ids().collect();

        assert_eq!(scene.preset(ids[0]).unwrap(), walk);
        assert_eq!(scene.preset(ids[1]).unwrap(), idle);

        scene
            .switch(ids[1], AnimationPreset::Fly, millis(100))
            .unwrap();
        assert_eq!(scene.preset(ids[1]).unwrap(), AnimationPreset::Fly);
        // Switching one character leaves the other's preset untouched.
        assert_eq!(scene.preset(ids[0]).unwrap(), walk);

        scene.set_loop_mode(ids[0], LoopMode::Once).unwrap();
        scene.set_loop_mode(ids[1], LoopMode::Once).unwrap();
        scene.clock_mut().play();
        scene.clock_mut().seek_to(millis(2_000));
        assert!(scene.is_finished());
    }

    #[test]
    fn characters_animate_on_the_shared_clock() {
        let mut scene = scene_from_presets([AnimationPreset::Walk, AnimationPreset::Wave]);
        scene.clock_mut().play();
        scene.clock_mut().set_speed(2.0);
        scene.clock_mut().advance(millis(50));

        assert_eq!(
            postures(&scene),
            [
                AnimationPreset::Walk.sample(millis(350)),
                AnimationPreset::Wave.sample(millis(100)),
            ]
        );
    }

    #[test]
    fn cycle_duration_is_the_lcm_of_all_presets() {
        assert_eq!(
            scene_from_presets([AnimationPreset::Walk]).cycle_duration(),
            Duration::from_secs(1)
        );
        assert_eq!(
            scene_from_presets([AnimationPreset::Walk, AnimationPreset::Run]).cycle_duration(),
            Duration::from_secs(3)
        );
        assert_eq!(
            scene_from_presets(AnimationPreset::ALL).cycle_duration(),
            Duration::from_secs(12)
        );
        assert_eq!(
            Scene::default().cycle_duration(),
            AnimationPreset::Idle.cycle_duration()
        );
    }

    #[test]
    fn scene_cycle_feeds_the_animation_schedule() {
        let scene = scene_from_presets([AnimationPreset::Walk, AnimationPreset::Run]);
        let schedule = AnimationSchedule::for_cycle(scene.cycle_duration(), 30, 1.0).unwrap();
        assert_eq!(schedule.duration(), Duration::from_secs(3));
        assert_eq!(schedule.frame_count(), 90);
    }

    #[test]
    fn loops_seamlessly_after_the_common_cycle() {
        for (presets, seconds) in [
            (vec![AnimationPreset::Walk], 1),
            (vec![AnimationPreset::Walk, AnimationPreset::Run], 3),
            (AnimationPreset::ALL.to_vec(), 12),
        ] {
            let mut scene = scene_from_presets(presets);
            let start = postures(&scene);
            scene
                .clock_mut()
                .seek_to(Duration::from_secs(seconds) * 1_000);
            assert_eq!(postures(&scene), start);
            assert!(!scene.is_finished());
        }
    }

    #[test]
    fn one_shot_character_holds_its_last_pose_until_the_clock_moves_back() {
        let mut scene = scene_from_presets([AnimationPreset::Walk, AnimationPreset::Idle]);
        let id = scene.ids().next().unwrap();
        scene.clock_mut().seek_to(millis(2_000));
        scene
            .switch(id, AnimationPreset::Walk, Duration::ZERO)
            .unwrap();
        scene.set_loop_mode(id, LoopMode::Once).unwrap();

        let walk_at = |time| scene.postures_at(millis(time)).next().unwrap();
        let last = AnimationPreset::Walk.sample(millis(999));
        assert_eq!(walk_at(2_600), AnimationPreset::Walk.sample(millis(600)));
        for frozen in [3_000, 3_400, 90_000] {
            assert_eq!(walk_at(frozen), last);
        }
        assert_eq!(
            walk_at(1_000),
            AnimationPreset::Walk.sample(Duration::ZERO),
            "not started yet"
        );
    }

    #[test]
    fn changing_the_loop_mode_does_not_move_the_character() {
        let mut scene = scene_from_presets([AnimationPreset::Walk]);
        let id = scene.ids().next().unwrap();
        scene.clock_mut().seek_to(millis(7_300));
        let pose = postures(&scene);

        scene.set_loop_mode(id, LoopMode::Once).unwrap();
        assert_eq!(postures(&scene), pose);
        scene.clock_mut().seek_to(millis(7_999));
        assert!(!scene.is_finished());
        scene.clock_mut().seek_to(millis(8_400));
        assert!(scene.is_finished());

        // Looping again starts over instead of jumping to where it would have been.
        scene.set_loop_mode(id, LoopMode::Loop).unwrap();
        assert_eq!(
            postures(&scene),
            [AnimationPreset::Walk.sample(AnimationPreset::Walk.representative_time())]
        );
    }

    #[test]
    fn seeking_back_wraps_before_the_start_only_while_every_character_loops() {
        let mut scene = scene_from_presets([AnimationPreset::Walk]);
        let id = scene.ids().next().unwrap();
        scene.seek_back(millis(100));
        assert_eq!(scene.clock().position(), millis(900));
        assert_eq!(
            postures(&scene),
            [AnimationPreset::Walk.sample(millis(150))]
        );
        scene.seek_back(millis(300));
        assert_eq!(scene.clock().position(), millis(600));

        scene.set_loop_mode(id, LoopMode::Once).unwrap();
        scene.seek_back(millis(700));
        assert_eq!(scene.clock().position(), Duration::ZERO);
    }

    #[test]
    fn removing_a_character_updates_the_cycle_without_moving_the_others() {
        let mut scene = scene_from_presets([AnimationPreset::Fly, AnimationPreset::Walk]);
        let ids: Vec<_> = scene.ids().collect();
        scene.clock_mut().seek_to(millis(3_400));
        assert_eq!(scene.cycle_duration(), Duration::from_secs(3));
        let walk = postures(&scene)[1];

        scene.remove_character(ids[0]).unwrap();
        assert_eq!(scene.cycle_duration(), Duration::from_secs(1));
        assert_eq!(postures(&scene), [walk]);
    }

    #[test]
    fn apply_animation_writes_postures_onto_characters() {
        let mut scene = scene_from_presets([AnimationPreset::Run]);
        scene.clock_mut().play();
        scene.clock_mut().seek_to(millis(150));
        let expected = scene.postures().next().unwrap();

        // The character still holds the neutral stand posture until applied.
        assert_ne!(scene.characters().next().unwrap().posture, expected);
        scene.apply_animation();
        assert_eq!(scene.characters().next().unwrap().posture, expected);
    }

    #[test]
    fn scene_bounding_box_and_auto_frame() {
        let mut scene = Scene::default();
        let (min, max) = scene.compute_bounding_box();
        assert_eq!(min, [-0.5, 0.0, -0.5]);
        assert_eq!(max, [0.5, 2.0, 0.5]);

        let mut c1 = character();
        c1.position = [-2.0, 0.0, 0.0];
        let mut c2 = character();
        c2.position = [2.0, 0.0, 0.0];

        scene.add_character(c1);
        scene.add_character(c2);

        let (min2, max2) = scene.compute_bounding_box();
        assert!(min2[0] <= -2.5);
        assert!(max2[0] >= 2.5);

        let initial_scale = scene.camera.zoom;
        scene.auto_frame_camera(60.0, 16.0 / 9.0);
        assert!(scene.camera.zoom < initial_scale);
        assert_eq!(scene.camera.target[0], 0.0);
        assert!(scene.camera.target[1] > 0.5);
    }
}
