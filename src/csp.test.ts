import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";

/** The policy Tauri puts on every page of a release build (issue #41). */
const config = JSON.parse(
  readFileSync(join(process.cwd(), "src-tauri", "tauri.conf.json"), "utf8"),
);
const policy = config.app.security.csp as Record<string, string>;

describe("content security policy (issue #41)", () => {
  it("allows nothing that is not listed", () => {
    expect(policy["default-src"]).toBe("'none'");
    expect(policy["script-src"]).toBe("'self'");
    expect(policy["style-src"]).toBe("'self'");
  });

  it("reaches no host but the app's own IPC", () => {
    const allowed = ["'none'", "'self'", "data:", "ipc:", "http://ipc.localhost"];
    const sources = Object.values(policy).flatMap((v) => v.split(" "));
    expect(sources.filter((s) => !allowed.includes(s))).toEqual([]);
  });

  it("allows data: for cover art only", () => {
    const withData = Object.keys(policy).filter((k) => policy[k].includes("data:"));
    expect(withData).toEqual(["img-src"]);
  });
});
