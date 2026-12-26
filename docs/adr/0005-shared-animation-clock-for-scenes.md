# Shared animation clock for scenes

Status: accepted

A scene has one `AnimationClock` for play, pause, seeking, speed, and looping. Each character has its own `AnimationPreset` and phase offset, and shows `preset.sample(clock + offset)`. `SceneAnimation` in the core crate owns this state, and native preview, `render --animate`, and the wasm adapter use it for one character and for many. This extends ADR 0003: `AnimationTimeline` stays available for callers that animate a single character themselves, and is built on the same clock.

## Considered options

- One `AnimationTimeline` per character. Rejected because every transport control would have to be applied to all of them, and they could drift apart.
- One preset for the whole scene. Rejected because a scene configuration gives every character its own posture.
- Keep multi-character scenes static. Rejected because the same characters would behave differently depending on how many there are.

## Consequences

- Characters start at the representative frame of their preset, so the first animated frame equals the still image.
- The clock loops after the least common multiple of the presets' cycles, when every character is back at its starting pose. For the built-in presets this is at most 12 seconds.
- Switching one character's preset returns the clock to position zero and moves the offsets of the others, so that they keep their pose.
- `OutputIntent::Animation` takes a cycle duration instead of a preset, since a scene has no single preset.
