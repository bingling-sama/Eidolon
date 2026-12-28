# Shared animation clock for scenes

Status: accepted. Supersedes `AnimationTimeline` in ADR 0003.

A scene has one `AnimationClock` for play, pause, seeking, and speed. The clock only counts: its position grows without wrapping, and it does not know when an animation ends. Each character has its own `AnimationPreset`, the clock position at which it started, and a loop mode. Its posture is a pure function of these and the clock position:

- A looping character repeats its cycle forever.
- A character that plays once holds its last pose as soon as `clock - start` reaches its cycle, and moves again when the clock is moved back before that.

`SceneAnimation` in the core crate owns this state. Native preview, `render --animate`, and the wasm adapter use it for one character and for many. `AnimationTimeline`, which played a single preset, is removed: a scene with one character covers it.

## Considered options

- One clock per character. Rejected because every transport control would have to be applied to all of them, and they could drift apart.
- One preset or one loop mode for the whole scene. Rejected because a scene configuration gives every character its own action.
- Let the clock wrap at the common cycle. Rejected because a character that has finished would start again at every wrap.
- Return the clock to zero when a character switches its action. Rejected because it interrupts the shared clock and has to move the start of every other character.
- Pause the clock once every character has finished. Rejected because stopping is a decision of the caller, which can ask `is_finished()`.
- Keep multi-character scenes static. Rejected because the same characters would behave differently depending on how many there are.

## Consequences

- Characters start at the representative frame of their preset, so the first animated frame equals the still image.
- A character that switches its action starts it at a phase that the caller chooses. The number keys of native preview and `set_character_animation` choose zero, the beginning of the action; `set_character_posture` chooses the representative frame.
- Switching a character's action, or changing its loop mode, affects neither the clock nor the other characters.
- The common cycle is the least common multiple of the presets' cycles, at most 12 seconds for the built-in presets and 4 seconds, the cycle of Idle, without characters. Offline output lasts for one common cycle and is seamless when every character loops; a character that plays once stays in its last pose until the output ends.
- A caller that shows the progress of one character has to remember the clock position at which it started.
- `OutputIntent::Animation` takes a cycle duration instead of a preset, since a scene has no single preset.
