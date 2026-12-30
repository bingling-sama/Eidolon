import { expect, test } from "@playwright/test";
import fs from "node:fs";
import { fileURLToPath } from "node:url";

const skinPath = fileURLToPath(
  new URL("../../../resources/bingling_sama.png", import.meta.url),
);
const capePath = fileURLToPath(
  new URL("../../../resources/Turtle_Cape.png", import.meta.url),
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
      capture: async () => (await renderer.captureFrame(120, 90, "png")).join(),
    };
  }, Array.from(fs.readFileSync(skinPath)));
  return page.evaluate(body, {
    cape: Array.from(fs.readFileSync(capePath)),
  });
}

test("a scene without characters reports an error but keeps its clock", async ({ page }) => {
  const result = await withRenderer(page, async () => {
    const { renderer } = window.__scene_test;
    renderer.setAnimationSpeed(2);
    renderer.setAnimationPlaying(true);
    renderer.advanceAnimation(0.1);
    const errors = [];
    try {
      renderer.renderFrame();
    } catch (error) {
      errors.push(String(error));
    }
    await renderer.captureFrame(64, 64).catch((error) => errors.push(String(error)));
    return { time: renderer.animationTime(), errors };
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
    const id = renderer.addCharacter(skin, "classic");
    renderer.setCharacterPosture(id, "walk");
    const posture = await capture();
    renderer.setCharacterAnimation(id, "walk");
    const start = await capture();
    renderer.seekAnimation(renderer.animationDuration() / 4);
    const quarter = await capture();
    return { posture, start, quarter };
  });

  expect(frames.start === frames.posture).toBe(false);
  expect(frames.quarter === frames.posture).toBe(true);
});

test("switching one character leaves the clock and the other character alone", async ({ page }) => {
  const result = await withRenderer(page, async () => {
    const { renderer, skin, capture } = window.__scene_test;
    const first = renderer.addCharacter(skin, "classic");
    const second = renderer.addCharacter(skin, "classic");
    renderer.setCharacterAnimation(second, "walk");
    renderer.seekAnimation(0.3);
    renderer.setCharacterAllPartsVisible(first, false);
    const before = await capture();
    renderer.setCharacterAnimation(first, "run");
    const after = await capture();
    return { before, after, time: renderer.animationTime() };
  });

  expect(result.time).toBeCloseTo(0.3, 5);
  expect(result.after === result.before).toBe(true);
});

test("a character that does not loop holds its last pose until the clock moves back", async ({ page }) => {
  const result = await withRenderer(page, async () => {
    const { renderer, skin, capture } = window.__scene_test;
    const id = renderer.addCharacter(skin, "classic");
    renderer.setCharacterAnimation(id, "walk");
    renderer.setCharacterAnimationLoop(id, false);
    const at = async (time) => {
      renderer.seekAnimation(time);
      return [renderer.animationFinished(), await capture()];
    };
    const [middle, end, later, back] = [await at(0.3), await at(1), await at(5.3), await at(0.3)];
    const looping = renderer.addCharacter(skin, "classic");
    renderer.seekAnimation(5.3);
    const withLooping = renderer.animationFinished();
    renderer.removeCharacter(looping);
    return { middle, end, later, back, withLooping, afterRemoval: renderer.animationFinished() };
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
    const [first, second] = ["classic", "slim"].map((type) => renderer.addCharacter(skin, type));
    const angles = (id) => [renderer.elytraPitch(id), renderer.elytraSpread(id)];
    const animated = angles(second);
    renderer.setCharacterElytraAngles(first, 12, 34);
    const overridden = [angles(first), angles(second)];
    renderer.resetCharacterElytraAngles(first);
    return { animated, overridden, reset: angles(first) };
  });

  expect(result.overridden).toEqual([[12, 34], result.animated]);
  expect(result.reset).toEqual(result.animated);
});

test("new characters are framed until a camera is chosen", async ({ page }) => {
  const frames = await withRenderer(page, async () => {
    const { renderer, skin, capture } = window.__scene_test;
    renderer.addCharacter(skin, "classic");
    const framed = await capture();
    renderer.clearCharacters();
    renderer.setCamera(180, 90, 0.5);
    renderer.addCharacter(skin, "classic");
    const chosen = await capture();
    renderer.clearCharacters();
    renderer.addCharacter(skin, "classic");
    const framedAgain = await capture();
    return { framed, chosen, framedAgain };
  });

  expect(frames.chosen === frames.framed).toBe(false);
  expect(frames.framedAgain === frames.framed).toBe(true);
});

test("unknown characters and names are reported by kind", async ({ page }) => {
  const errors = await withRenderer(page, () => {
    const { renderer, skin } = window.__scene_test;
    const id = renderer.addCharacter(skin, "classic");
    return [
      () => renderer.setCharacterPosture(id + 1, "walk"),
      () => renderer.setCharacterPosture(id, "walking"),
      () => renderer.addCharacter(skin, "wide"),
      () => renderer.advanceAnimation(-1),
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

test("errors are thrown as Error objects with name and machine code", async ({ page }) => {
  const result = await withRenderer(page, () => {
    const { renderer, skin } = window.__scene_test;
    const id = renderer.addCharacter(skin, "classic");
    const seen = [];
    for (const call of [
      () => renderer.setCharacterPosture(id + 1, "walk"),
      () => renderer.setCharacterPosture(id, "walking"),
    ]) {
      try {
        call();
        seen.push({ name: "no-error" });
      } catch (error) {
        seen.push({
          name: error.name,
          code: error.code,
          isError: error instanceof Error,
          message: error.message,
        });
      }
    }
    return seen;
  });

  expect(result).toHaveLength(2);
  expect(result[0].name).toBe("EidolonError");
  expect(result[0].code).toBe("not_found");
  expect(result[0].isError).toBe(true);
  expect(result[0].message).toContain("Not found: character");
  expect(result[1].name).toBe("EidolonError");
  expect(result[1].code).toBe("invalid_value");
});

test("loadScene and toSceneSpec round-trip a scene through SceneSpec", async ({ page }) => {
  const result = await withRenderer(page, async () => {
    const { renderer, skin } = window.__scene_test;
    // A fresh renderer without a registered texture must reject the scene.
    const missing = {
      viewport: { width: 120, height: 90 },
      characters: [{
        texture: "skin:steve",
        skinType: "classic",
        animation: "idle",
        loopMode: "loop",
        visibility: {
          head: { inner: true, outer: true },
          body: { inner: true, outer: true },
          rightArm: { inner: true, outer: true },
          leftArm: { inner: true, outer: true },
          rightLeg: { inner: true, outer: true },
          leftLeg: { inner: true, outer: true },
        },
        position: [0, 0, 0],
        rotation: [0, 0, 0],
      }],
    };
    let missingError = null;
    try {
      renderer.loadScene(missing);
    } catch (error) {
      missingError = error.code;
    }

    // Register the texture, then load a full scene and read it back out.
    renderer.registerTexture("skin:steve", skin);
    renderer.loadScene(missing);
    const spec = JSON.parse(renderer.toSceneSpec());
    const before = await renderer.captureFrame(120, 90, "png");
    // Loading the same spec again is stable.
    renderer.loadScene(spec);
    const after = await renderer.captureFrame(120, 90, "png");
    return {
      missingError,
      characterCount: renderer.getCharacterCount(),
      specCharacterCount: spec.characters.length,
      skinType: spec.characters[0].skinType,
      loopMode: spec.characters[0].loopMode,
      stable: before.join() === after.join(),
    };
  });

  expect(result.missingError).toBe("not_found");
  expect(result.characterCount).toBe(1);
  expect(result.specCharacterCount).toBe(1);
  expect(result.skinType).toBe("classic");
  expect(result.loopMode).toBe("loop");
  expect(result.stable).toBe(true);
});

test("a partial camera spec keeps auto-framing then applies preset and explicit fields", async ({ page }) => {
  const result = await withRenderer(page, async () => {
    const { renderer, skin } = window.__scene_test;
    renderer.registerTexture("skin:offset", skin);
    const character = {
      texture: "skin:offset",
      skinType: "classic",
      animation: "idle",
      loopMode: "loop",
      visibility: {
        head: { inner: true, outer: true },
        body: { inner: true, outer: true },
        rightArm: { inner: true, outer: true },
        leftArm: { inner: true, outer: true },
        rightLeg: { inner: true, outer: true },
        leftLeg: { inner: true, outer: true },
      },
      position: [5, 0, 0],
      rotation: [0, 0, 0],
    };
    const base = { viewport: { width: 200, height: 150 }, characters: [character] };

    // No camera: the offset character is auto-framed (target.x near 5, some zoom).
    renderer.loadScene(base);
    const framed = JSON.parse(renderer.toSceneSpec()).camera;

    // A partial camera (viewPreset + yaw) must still auto-frame, then apply the orthographic
    // preset and the explicit yaw on top.
    renderer.loadScene({ ...base, camera: { viewPreset: "front", yaw: 200 } });
    const overlaid = JSON.parse(renderer.toSceneSpec()).camera;

    return { framed, overlaid };
  });

  // The target follows the offset character in both cases (x close to 5).
  expect(result.framed.target[0]).toBeCloseTo(5, 0);
  expect(result.overlaid.target[0]).toBeCloseTo(5, 0);
  // Auto-framing zoom is unchanged by a spec that doesn't name zoom.
  expect(result.overlaid.zoom).toBeCloseTo(result.framed.zoom, 5);
  // The front preset is orthographic, and the explicit yaw wins.
  expect(result.overlaid.projection).toBe("orthographic");
  expect(result.overlaid.yaw).toBe(200);
});

test("removing a character keeps a shared registered texture for the others", async ({ page }) => {
  const result = await withRenderer(page, () => {
    const { renderer, skin } = window.__scene_test;
    renderer.registerTexture("shared", skin);
    const character = (texture) => ({
      texture,
      skinType: "classic",
      animation: "idle",
      loopMode: "loop",
      visibility: {
        head: { inner: true, outer: true },
        body: { inner: true, outer: true },
        rightArm: { inner: true, outer: true },
        leftArm: { inner: true, outer: true },
        rightLeg: { inner: true, outer: true },
        leftLeg: { inner: true, outer: true },
      },
      position: [0, 0, 0],
      rotation: [0, 0, 0],
    });
    const spec = {
      viewport: { width: 200, height: 150 },
      characters: [character("shared"), character("shared")],
    };
    renderer.loadScene(spec);

    // Removing one character must not evict the "shared" key the other still references.
    const ids = JSON.parse(renderer.toSceneSpec()).characters.map((c) => c.id);
    renderer.removeCharacter(Number(ids[0]));
    renderer.loadScene(JSON.parse(renderer.toSceneSpec()));
    const afterRemoval = renderer.getCharacterCount();

    // Replacing one character's skin with a fresh (unregistered) texture keeps the other intact,
    // and the remaining character still resolves "shared".
    renderer.setCharacterSkin(Number(ids[1]), skin, "classic");
    renderer.loadScene(JSON.parse(renderer.toSceneSpec()));
    const afterSkinSwap = renderer.getCharacterCount();

    return { afterRemoval, afterSkinSwap };
  });

  expect(result.afterRemoval).toBe(1);
  expect(result.afterSkinSwap).toBe(1);
});

test("a failed equipment replacement keeps the previous cape and its texture", async ({ page }) => {
  const result = await withRenderer(page, (capeArgs) => {
    const { renderer, skin } = window.__scene_test;
    const capeBytes = capeArgs.cape;
    const character = {
      texture: "skin:steve",
      skinType: "classic",
      animation: "idle",
      loopMode: "loop",
      visibility: {
        head: { inner: true, outer: true },
        body: { inner: true, outer: true },
        rightArm: { inner: true, outer: true },
        leftArm: { inner: true, outer: true },
        rightLeg: { inner: true, outer: true },
        leftLeg: { inner: true, outer: true },
      },
      position: [0, 0, 0],
      rotation: [0, 0, 0],
      backEquipment: { texture: "cape:good", kind: "cape" },
    };
    renderer.registerTexture("skin:steve", skin);
    renderer.registerTexture("cape:good", new Uint8Array(capeBytes));
    renderer.loadScene({
      viewport: { width: 200, height: 150 },
      characters: [character],
    });
    const id = Number(JSON.parse(renderer.toSceneSpec()).characters[0].id);

    let error = null;
    try {
      // Invalid PNG bytes must fail the equipment load.
      renderer.setCharacterCape(id, new Uint8Array([1, 2, 3, 4]));
    } catch (caught) {
      error = String(caught);
    }

    // The previous cape is intact and the scene still round-trips.
    const spec = JSON.parse(renderer.toSceneSpec());
    renderer.loadScene(spec);
    const backEquipment = JSON.parse(renderer.toSceneSpec()).characters[0].backEquipment;
    return { error, backEquipment, count: renderer.getCharacterCount() };
  });

  expect(result.error).toBeTruthy();
  expect(result.backEquipment.kind).toBe("cape");
  expect(result.backEquipment.texture).toBe("cape:good");
  expect(result.count).toBe(1);
});
