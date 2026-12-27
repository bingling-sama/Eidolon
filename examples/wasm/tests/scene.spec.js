import { expect, test } from "@playwright/test";
import fs from "node:fs";
import { fileURLToPath } from "node:url";

const skinPath = fileURLToPath(
  new URL("../../../resources/bingling_sama.png", import.meta.url),
);

/** Evaluate `body` in the page after giving it a renderer of its own in `window.__scene_test`. */
async function withRenderer(page, body) {
  await page.goto("/");
  await expect(page.locator("#result")).toHaveAttribute("data-renderer-ready", "true");
  await page.evaluate(async (skinBytes) => {
    const { CanvasRenderer } = await import("/pkg/eidolon.js");
    const canvas = document.createElement("canvas");
    canvas.width = 400;
    canvas.height = 300;
    const renderer = await CanvasRenderer.new(canvas);
    window.__scene_test = {
      renderer,
      skin: new Uint8Array(skinBytes),
      capture: async () => (await renderer.capture_frame(120, 90, "png")).join(),
    };
  }, Array.from(fs.readFileSync(skinPath)));
  return page.evaluate(body);
}

test("a scene without characters reports an error but keeps its clock", async ({ page }) => {
  const result = await withRenderer(page, async () => {
    const { renderer } = window.__scene_test;
    renderer.set_animation_speed(2);
    renderer.set_animation_playing(true);
    renderer.advance_animation(0.1);
    const errors = [];
    try {
      renderer.render_frame();
    } catch (error) {
      errors.push(String(error));
    }
    await renderer.capture_frame(64, 64).catch((error) => errors.push(String(error)));
    return { time: renderer.animation_time(), errors };
  });

  expect(result.time).toBeCloseTo(0.2, 5);
  expect(result.errors).toHaveLength(2);
  for (const error of result.errors) {
    expect(error).toContain("Invalid state: the scene has no characters");
  }
});

test("a posture starts at its representative frame and an animation at phase zero", async ({ page }) => {
  const frames = await withRenderer(page, async () => {
    const { renderer, skin, capture } = window.__scene_test;
    const id = renderer.add_character(skin, "classic");
    renderer.set_character_posture(id, "walk");
    const posture = await capture();
    renderer.set_character_animation(id, "walk");
    const start = await capture();
    renderer.seek_animation(renderer.animation_duration() / 4);
    const quarter = await capture();
    return { posture, start, quarter };
  });

  expect(frames.start === frames.posture).toBe(false);
  expect(frames.quarter === frames.posture).toBe(true);
});

test("switching one character leaves the clock and the other character alone", async ({ page }) => {
  const result = await withRenderer(page, async () => {
    const { renderer, skin, capture } = window.__scene_test;
    const first = renderer.add_character(skin, "classic");
    const second = renderer.add_character(skin, "classic");
    renderer.set_character_animation(second, "walk");
    renderer.seek_animation(0.3);
    renderer.set_character_all_parts_visible(first, false);
    const before = await capture();
    renderer.set_character_animation(first, "run");
    const after = await capture();
    return { before, after, time: renderer.animation_time() };
  });

  expect(result.time).toBeCloseTo(0.3, 5);
  expect(result.after === result.before).toBe(true);
});

test("a character that does not loop holds its last pose until the clock moves back", async ({ page }) => {
  const result = await withRenderer(page, async () => {
    const { renderer, skin, capture } = window.__scene_test;
    const id = renderer.add_character(skin, "classic");
    renderer.set_character_animation(id, "walk");
    renderer.set_character_animation_loop(id, false);
    const at = async (time) => {
      renderer.seek_animation(time);
      return [renderer.animation_finished(), await capture()];
    };
    const [middle, end, later, back] = [await at(0.3), await at(1), await at(5.3), await at(0.3)];
    const looping = renderer.add_character(skin, "classic");
    renderer.seek_animation(5.3);
    const withLooping = renderer.animation_finished();
    renderer.remove_character(looping);
    return { middle, end, later, back, withLooping, afterRemoval: renderer.animation_finished() };
  });

  expect([result.middle, result.end, result.later, result.back].map(([finished]) => finished))
    .toEqual([false, true, true, false]);
  expect(result.later[1] === result.end[1]).toBe(true);
  expect(result.end[1] === result.middle[1]).toBe(false);
  expect(result.back[1] === result.middle[1]).toBe(true);
  expect(result.withLooping).toBe(false);
  expect(result.afterRemoval).toBe(true);
});

test("elytra angles belong to one character", async ({ page }) => {
  const result = await withRenderer(page, () => {
    const { renderer, skin } = window.__scene_test;
    const [first, second] = ["classic", "slim"].map((type) => renderer.add_character(skin, type));
    const angles = (id) => [renderer.elytra_pitch(id), renderer.elytra_spread(id)];
    const animated = angles(second);
    renderer.set_character_elytra_angles(first, 12, 34);
    const overridden = [angles(first), angles(second)];
    renderer.reset_character_elytra_angles(first);
    return { animated, overridden, reset: angles(first) };
  });

  expect(result.overridden).toEqual([[12, 34], result.animated]);
  expect(result.reset).toEqual(result.animated);
});

test("new characters are framed until a camera is chosen", async ({ page }) => {
  const frames = await withRenderer(page, async () => {
    const { renderer, skin, capture } = window.__scene_test;
    renderer.add_character(skin, "classic");
    const framed = await capture();
    renderer.clear_characters();
    renderer.set_camera(180, 90, 0.5);
    renderer.add_character(skin, "classic");
    const chosen = await capture();
    renderer.clear_characters();
    renderer.add_character(skin, "classic");
    const framedAgain = await capture();
    return { framed, chosen, framedAgain };
  });

  expect(frames.chosen === frames.framed).toBe(false);
  expect(frames.framedAgain === frames.framed).toBe(true);
});

test("unknown characters and names are reported by kind", async ({ page }) => {
  const errors = await withRenderer(page, () => {
    const { renderer, skin } = window.__scene_test;
    const id = renderer.add_character(skin, "classic");
    return [
      () => renderer.set_character_posture(id + 1, "walk"),
      () => renderer.set_character_posture(id, "walking"),
      () => renderer.add_character(skin, "wide"),
      () => renderer.advance_animation(-1),
    ].map((call) => {
      try {
        call();
        return "no error";
      } catch (error) {
        return String(error);
      }
    });
  });

  expect(errors[0]).toContain("Not found: character");
  expect(errors[1]).toContain("Invalid value:");
  expect(errors[2]).toContain("Invalid value: unknown skin type: 'wide'");
  expect(errors[3]).toContain("Invalid value:");
});
