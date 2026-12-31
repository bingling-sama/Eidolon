import { expect, test } from "@playwright/test";
import fs from "node:fs";
import { fileURLToPath } from "node:url";

const skinPath = fileURLToPath(
  new URL("../../../resources/bingling_sama.png", import.meta.url),
);
const capePath = fileURLToPath(
  new URL("../../../resources/Turtle_Cape.png", import.meta.url),
);
// 64×32 (2:1) skin atlas used as a background image in the fit tests.
const backgroundPath = fileURLToPath(
  new URL("../../../resources/SSSSSteven.png", import.meta.url),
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
    background: Array.from(fs.readFileSync(backgroundPath)),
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

test("removing one character keeps a shared registered texture for the other", async ({ page }) => {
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
    renderer.loadScene({
      viewport: { width: 200, height: 150 },
      characters: [character("shared"), character("shared")],
    });

    // Removing one character must not evict the "shared" key the other still references.
    // loadScene assigns runtime ids from 0, so the first character is runtime id 0.
    renderer.removeCharacter(0);
    renderer.loadScene(JSON.parse(renderer.toSceneSpec()));
    const remaining = JSON.parse(renderer.toSceneSpec()).characters;

    return { count: renderer.getCharacterCount(), texture: remaining[0].texture };
  });

  expect(result.count).toBe(1);
  expect(result.texture).toBe("shared");
});

test("replacing one character's skin keeps the other's shared texture", async ({ page }) => {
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
    renderer.loadScene({
      viewport: { width: 200, height: 150 },
      characters: [character("shared"), character("shared")],
    });

    // Replace only one character's skin with a fresh (unregistered) texture. The other keeps
    // referencing "shared", so the round-trip still resolves for both.
    renderer.setCharacterSkin(1, skin, "classic");
    renderer.loadScene(JSON.parse(renderer.toSceneSpec()));
    const characters = JSON.parse(renderer.toSceneSpec()).characters;

    return { count: renderer.getCharacterCount(), textures: characters.map((c) => c.texture) };
  });

  expect(result.count).toBe(2);
  // Exactly one character still references the shared registered key.
  expect(result.textures.filter((t) => t === "shared")).toHaveLength(1);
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
    let error = null;
    try {
      // Invalid PNG bytes must fail the equipment load. The lone character is runtime id 0.
      renderer.setCharacterCape(0, new Uint8Array([1, 2, 3, 4]));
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

test("generated texture keys avoid caller-registered keys", async ({ page }) => {
  const result = await withRenderer(page, () => {
    const { renderer, skin } = window.__scene_test;
    // Reserve an internal-looking key, then add a character. The generated key must skip "skin:0"
    // instead of overwriting the caller's bytes.
    renderer.registerTexture("skin:0", skin);
    renderer.addCharacter(skin, "classic");
    const texture = JSON.parse(renderer.toSceneSpec()).characters[0].texture;
    // The caller's "skin:0" is still the registered skin: a scene naming it loads and renders.
    renderer.registerTexture("shared", skin);
    renderer.loadScene({
      viewport: { width: 200, height: 150 },
      characters: [{
        texture: "skin:0",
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
    });
    return { generated: texture, registeredSurvived: renderer.getCharacterCount() === 1 };
  });

  expect(result.generated).not.toBe("skin:0");
  expect(result.registeredSurvived).toBe(true);
});

test("a shared internal key survives removing one character", async ({ page }) => {
  const result = await withRenderer(page, () => {
    const { renderer, skin } = window.__scene_test;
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
    // Both characters name the same renderer-generated key obtained from a prior toSceneSpec.
    renderer.addCharacter(skin, "classic");
    const internalKey = JSON.parse(renderer.toSceneSpec()).characters[0].texture;
    renderer.loadScene({
      viewport: { width: 200, height: 150 },
      characters: [character(internalKey), character(internalKey)],
    });

    // Removing one must not drop the shared internal key the other still references.
    // loadScene assigns runtime ids from 0, so the first character is runtime id 0.
    renderer.removeCharacter(0);
    renderer.loadScene(JSON.parse(renderer.toSceneSpec()));
    const remaining = JSON.parse(renderer.toSceneSpec()).characters;
    return {
      count: renderer.getCharacterCount(),
      sharedSurvived: remaining.length === 1 && remaining[0].texture === internalKey,
    };
  });

  expect(result.count).toBe(1);
  expect(result.sharedSurvived).toBe(true);
});

test("a shared internal key survives re-skinning one character", async ({ page }) => {
  const result = await withRenderer(page, () => {
    const { renderer, skin } = window.__scene_test;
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
    // Both characters name the same renderer-generated internal key.
    renderer.addCharacter(skin, "classic");
    const internalKey = JSON.parse(renderer.toSceneSpec()).characters[0].texture;
    renderer.loadScene({
      viewport: { width: 200, height: 150 },
      characters: [character(internalKey), character(internalKey)],
    });

    // Re-skin only one character with fresh bytes; the other still references the shared key.
    renderer.setCharacterSkin(1, skin, "classic");
    renderer.loadScene(JSON.parse(renderer.toSceneSpec()));
    const textures = JSON.parse(renderer.toSceneSpec()).characters.map((c) => c.texture);

    return {
      count: renderer.getCharacterCount(),
      sharedSurvived: textures.filter((t) => t === internalKey).length === 1,
    };
  });

  expect(result.count).toBe(2);
  expect(result.sharedSurvived).toBe(true);
});

test("external ids and nametag see-through survive a load/export round-trip", async ({ page }) => {
  const result = await withRenderer(page, () => {
    const { renderer, skin } = window.__scene_test;
    renderer.registerTexture("skin:steve", skin);
    renderer.registerTexture("skin:alex", skin);
    const character = (id, seeThrough) => ({
      id,
      texture: id === "steve" ? "skin:steve" : "skin:alex",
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
      nametag: id.toUpperCase(),
      nametagSeeThrough: seeThrough,
    });
    renderer.loadScene({
      viewport: { width: 200, height: 150 },
      characters: [character("steve", true), character("alex", false)],
    });
    renderer.loadScene(JSON.parse(renderer.toSceneSpec()));
    const afterRoundtrip = JSON.parse(renderer.toSceneSpec()).characters;
    const byId = Object.fromEntries(afterRoundtrip.map((c) => [c.id, c]));

    // Removing the first character (runtime id 0) keeps the second's external id intact.
    renderer.removeCharacter(0);
    renderer.loadScene(JSON.parse(renderer.toSceneSpec()));
    const afterRemoval = JSON.parse(renderer.toSceneSpec()).characters;

    return {
      ids: afterRoundtrip.map((c) => c.id).sort(),
      steve: byId.steve,
      alex: byId.alex,
      remaining: afterRemoval.map((c) => c.id),
    };
  });

  expect(result.ids).toEqual(["alex", "steve"]);
  expect(result.steve.nametag).toBe("STEVE");
  expect(result.steve.nametagSeeThrough).toBe(true);
  expect(result.alex.nametag).toBe("ALEX");
  expect(result.alex.nametagSeeThrough).toBe(false);
  expect(result.remaining).toEqual(["alex"]);
});

test("mixed explicit and omitted ids never produce duplicate exported ids", async ({ page }) => {
  const result = await withRenderer(page, () => {
    const { renderer, skin } = window.__scene_test;
    renderer.registerTexture("s", skin);
    const character = (id) => ({
      ...(id === undefined ? {} : { id }),
      texture: "s",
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
    const roundtrip = (characters) => {
      renderer.loadScene({ viewport: { width: 200, height: 150 }, characters });
      renderer.loadScene(JSON.parse(renderer.toSceneSpec()));
      const out = JSON.parse(renderer.toSceneSpec()).characters;
      return { count: renderer.getCharacterCount(), ids: out.map((c) => c.id) };
    };

    // First explicit "1", second omitted: export must not emit two "1".
    const a = roundtrip([character("1"), character(undefined)]);
    // First omitted, second explicit "0".
    const b = roundtrip([character(undefined), character("0")]);
    // Load an explicit "1", then addCharacter appends a fresh (omitted) id.
    renderer.loadScene({
      viewport: { width: 200, height: 150 },
      characters: [character("1")],
    });
    renderer.addCharacter(skin, "classic");
    renderer.loadScene(JSON.parse(renderer.toSceneSpec()));
    const c = JSON.parse(renderer.toSceneSpec()).characters;
    return { a, b, cIds: c.map((x) => x.id), cCount: renderer.getCharacterCount() };
  });

  // Each round-trip succeeds with the same character count and no duplicate explicit id.
  expect(result.a.count).toBe(2);
  expect(new Set(result.a.ids).size).toBe(result.a.ids.length);
  expect(result.a.ids).toContain("1");
  expect(result.b.count).toBe(2);
  expect(new Set(result.b.ids).size).toBe(result.b.ids.length);
  expect(result.b.ids).toContain("0");
  expect(result.cCount).toBe(2);
  expect(new Set(result.cIds).size).toBe(result.cIds.length);
  expect(result.cIds).toContain("1");
});

test("setCamera rejects an out-of-range zoom and keeps the previous camera", async ({ page }) => {
  const result = await withRenderer(page, () => {
    const { renderer, skin } = window.__scene_test;
    renderer.addCharacter(skin, "classic");
    renderer.setCamera(180, 90, 1);
    const before = JSON.parse(renderer.toSceneSpec()).camera;

    const rejected = [];
    for (const zoom of [0.09, 20]) {
      try {
        renderer.setCamera(180, 90, zoom);
        rejected.push({ zoom, error: null });
      } catch (error) {
        rejected.push({ zoom, error: String(error) });
      }
    }
    const after = JSON.parse(renderer.toSceneSpec()).camera;

    // A legal zoom still round-trips through loadScene.
    renderer.setCamera(180, 90, 10);
    renderer.loadScene(JSON.parse(renderer.toSceneSpec()));
    const ten = JSON.parse(renderer.toSceneSpec()).camera.zoom;

    return { before, after, rejected, ten };
  });

  expect(result.rejected.every((r) => r.error !== null)).toBe(true);
  expect(result.after.zoom).toBe(1);
  expect(result.after.yaw).toBe(180);
  expect(result.ten).toBe(10);
});

test("a loaded background image keeps its spec fit", async ({ page }) => {
  const result = await withRenderer(page, async (args) => {
    const { renderer, skin } = window.__scene_test;
    renderer.registerTexture("bg:two-to-one", new Uint8Array(args.background));
    renderer.registerTexture("skin:bg", skin);
    const character = {
      texture: "skin:bg",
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
    };
    const frames = {};
    for (const fit of ["contain", "cover", "stretch"]) {
      renderer.loadScene({
        viewport: { width: 200, height: 200 },
        background: { image: { texture: "bg:two-to-one", fit } },
        characters: [character],
      });
      frames[fit] = {
        exported: JSON.parse(renderer.toSceneSpec()).background.image.fit,
        shot: await renderer.captureFrame(200, 200, "png").then((b) => b.join()),
      };
    }
    return frames;
  });

  // The spec fit is preserved verbatim for each mode.
  expect(result.contain.exported).toBe("contain");
  expect(result.cover.exported).toBe("cover");
  expect(result.stretch.exported).toBe("stretch");
  // Different fit modes actually frame differently on a square canvas with a 2:1 image.
  expect(result.contain.shot === result.cover.shot).toBe(false);
  expect(result.contain.shot === result.stretch.shot).toBe(false);
  expect(result.cover.shot === result.stretch.shot).toBe(false);
});

test("a background reusing a character's internal key survives a re-skin", async ({ page }) => {
  const result = await withRenderer(page, () => {
    const { renderer, skin } = window.__scene_test;
    // No registerTexture: the character's internal key is the only reference.
    renderer.addCharacter(skin, "classic");
    const spec = JSON.parse(renderer.toSceneSpec());
    const internalKey = spec.characters[0].texture;
    spec.background = { image: { texture: internalKey, fit: "cover" } };
    renderer.loadScene(spec);

    // Re-skin the character (runtime id 0). The old internal key is still the background's
    // only reference, so it must survive the swap.
    renderer.setCharacterSkin(0, skin, "classic");

    // The exported background still names the internal key, so re-loading must resolve it.
    let reloaded;
    try {
      renderer.loadScene(JSON.parse(renderer.toSceneSpec()));
      reloaded = JSON.parse(renderer.toSceneSpec());
    } catch (error) {
      return { error: String(error), reloaded: null };
    }
    return { error: null, reloaded };
  });

  expect(result.error).toBeNull();
  expect(result.reloaded.background.image.fit).toBe("cover");
  expect(result.reloaded.background.image.texture).toBe("skin:0");
  expect(result.reloaded.characters).toHaveLength(1);
  expect(result.reloaded.characters[0].texture).not.toBe(result.reloaded.background.image.texture);
});

test("failed image and panorama decodes preserve the background without staging textures", async ({ page }) => {
  const result = await withRenderer(page, (args) => {
    const { renderer, skin } = window.__scene_test;
    const bg = new Uint8Array(args.background);
    const invalid = new Uint8Array([1, 2, 3, 4]);
    renderer.addCharacter(skin, "classic");
    renderer.setBackgroundImage(bg);
    const first = JSON.parse(renderer.toSceneSpec()).background;

    const expectDecodeFailure = (kind, apply) => {
      try {
        apply();
      } catch (error) {
        if (error.name !== "EidolonError" || error.code !== "texture") throw error;
        const retained = JSON.parse(renderer.toSceneSpec());
        renderer.loadScene(retained);
        return retained.background;
      }
      throw new Error(`Invalid ${kind} unexpectedly decoded`);
    };
    const afterImage = expectDecodeFailure("image", () => renderer.setBackgroundImage(invalid));
    const afterPanorama = expectDecodeFailure("panorama", () => renderer.setPanorama(invalid));

    renderer.setBackgroundImage(bg);
    const next = JSON.parse(renderer.toSceneSpec()).background;
    return { first, afterImage, afterPanorama, next };
  });

  expect(result.afterImage).toEqual(result.first);
  expect(result.afterPanorama).toEqual(result.first);
  // Both setters share the renderer's monotonic key sequence. Staging before decode
  // would leave a gap even though the orphaned bytes never appear in toSceneSpec().
  const [prefix, index] = result.first.image.texture.split(":");
  expect(result.next.image.texture).toBe(`${prefix}:${Number(index) + 1}`);
});

test("replacing, switching and clearing backgrounds releases only internal textures", async ({ page }) => {
  const result = await withRenderer(page, (args) => {
    const { renderer, skin } = window.__scene_test;
    const bg = new Uint8Array(args.background);
    renderer.addCharacter(skin, "classic");
    const empty = JSON.parse(renderer.toSceneSpec());

    const expectReleased = (spec, operation) => {
      const key = spec.background.image?.texture ?? spec.background.panorama;
      try {
        renderer.loadScene(spec);
      } catch (error) {
        if (error.code !== "not_found" || !error.message.includes(`texture '${key}'`)) throw error;
        // The character and the current background must still resolve after the failed lookup.
        renderer.loadScene(JSON.parse(renderer.toSceneSpec()));
        return;
      }
      throw new Error(`Background '${key}' is still available after ${operation}`);
    };
    renderer.setBackgroundImage(bg);
    const first = JSON.parse(renderer.toSceneSpec());
    renderer.setBackgroundImage(bg);
    expectReleased(first, "replacing the image");
    const second = JSON.parse(renderer.toSceneSpec());
    renderer.setPanorama(bg);
    expectReleased(second, "switching to a panorama");
    const panorama = JSON.parse(renderer.toSceneSpec());
    renderer.clearBackground();
    expectReleased(panorama, "clearing the panorama");
    const cleared = JSON.parse(renderer.toSceneSpec()).background;

    renderer.setBackgroundImage(bg);
    const replaced = JSON.parse(renderer.toSceneSpec());
    renderer.loadScene(empty);
    expectReleased(replaced, "loading another scene");

    renderer.registerTexture("user-bg", bg);
    const registered = { ...empty, background: { panorama: "user-bg" } };
    renderer.loadScene(registered);
    renderer.clearBackground();
    renderer.loadScene(registered);
    const reloaded = JSON.parse(renderer.toSceneSpec()).background;
    return { panorama, cleared, reloaded };
  });

  expect(result.panorama.background.panorama).toBeTruthy();
  expect(result.cleared).toBeNull();
  expect(result.reloaded.panorama).toBe("user-bg");
});
