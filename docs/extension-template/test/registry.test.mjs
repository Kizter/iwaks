import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { test } from "node:test";

const at = (path) => new URL(`../${path}`, import.meta.url);
const packed = existsSync(at("registry.json"));

test("the registry lists every extension as it was packed", { skip: !packed && "nothing packed yet" }, () => {
  const { extensions } = JSON.parse(readFileSync(at("registry.json")));
  assert.deepEqual(extensions.map((e) => e.id).sort(), readdirSync(at("extensions")).sort());
  for (const entry of extensions) {
    const manifest = JSON.parse(readFileSync(at(`extensions/${entry.id}/manifest.json`)));
    assert.equal(entry.version, manifest.version, `${entry.id}: pack it again`);
    const file = readFileSync(at(entry.url.split("/").pop()));
    assert.equal(createHash("sha256").update(file).digest("hex"), entry.sha256);
  }
});
