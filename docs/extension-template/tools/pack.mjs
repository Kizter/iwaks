// npm run pack
//
// Writes one .iwx file per extension, and the registry.json Iwaks reads.
import { createHash } from "node:crypto";
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { crc32 } from "node:zlib";

const at = (path) => new URL(`../${path}`, import.meta.url);

function fail(message) {
  console.error(message);
  process.exit(1);
}

/** A ZIP without compression or dates: the same files always give the same bytes. */
function zip(files) {
  const parts = [];
  const list = [];
  let offset = 0;
  for (const [name, data] of files) {
    const shared = Buffer.alloc(26);
    shared.writeUInt16LE(20, 0); // needs ZIP 2.0
    shared.writeUInt16LE(0x21, 8); // 1 January 1980
    shared.writeUInt32LE(crc32(data), 10);
    shared.writeUInt32LE(data.length, 14);
    shared.writeUInt32LE(data.length, 18);
    shared.writeUInt16LE(name.length, 22);
    parts.push(Buffer.from("PK\x03\x04"), shared, Buffer.from(name), data);

    const rest = Buffer.alloc(14);
    rest.writeUInt32LE(offset, 10);
    list.push(Buffer.from("PK\x01\x02\x14\x00"), shared, rest, Buffer.from(name));
    offset += 30 + name.length + data.length;
  }
  const directory = Buffer.concat(list);
  const end = Buffer.alloc(18);
  end.writeUInt16LE(files.length, 4);
  end.writeUInt16LE(files.length, 6);
  end.writeUInt32LE(directory.length, 8);
  end.writeUInt32LE(offset, 12);
  return Buffer.concat([...parts, directory, Buffer.from("PK\x05\x06"), end]);
}

/** The mistakes that are easy to make. Iwaks checks everything again. */
function mistake(folder, { id, name, version, apiVersion, domains }) {
  if (id !== folder) return `the id must be the folder's name, "${folder}"`;
  if (!/^[a-z0-9]+(-[a-z0-9]+)*$/.test(id)) return "the id may only have a-z, 0-9 and single dashes";
  if (!name) return "the name is missing";
  if (!/^\d+\.\d+\.\d+$/.test(version)) return "the version must look like 1.0.0";
  if (apiVersion !== 1) return "apiVersion must be 1";
  if (!Array.isArray(domains)) return "domains must be a list";
  const address = domains.find((d) => /[/:]/.test(d) && !d.startsWith("["));
  if (address) return `"${address}" must be a domain only, like example.org`;
  return null;
}

const repo = JSON.parse(readFileSync(at("repo.json"), "utf8"));
if (/\/YOU\/|\/REPO\//.test(repo.url)) fail("Put your own address in repo.json first.");

const packages = readdirSync(at("extensions")).map((folder) => {
  const read = (name) => [name, readFileSync(at(`extensions/${folder}/${name}`))];
  const files = ["manifest.json", "index.js"].map(read);
  if (existsSync(at(`extensions/${folder}/icon.png`))) files.push(read("icon.png"));

  const manifest = JSON.parse(files[0][1]);
  const wrong = mistake(folder, manifest);
  if (wrong) fail(`${folder}: ${wrong}`);

  const { id, name, version, minAppVersion } = manifest;
  const bytes = zip(files);
  // With the version, so that a list cached somewhere still finds its own files.
  const file = `${id}-${version}.iwx`;
  if (existsSync(at(file)) && !readFileSync(at(file)).equals(bytes)) {
    fail(`${id} changed since ${version} was packed. Raise the version in its manifest.json.`);
  }
  const sha256 = createHash("sha256").update(bytes).digest("hex");
  const url = `${repo.url.replace(/\/+$/, "")}/${file}`;
  return { file, bytes, entry: { id, name, version, minAppVersion, url, sha256 } };
});

for (const { file, bytes } of packages) {
  writeFileSync(at(file), bytes);
  console.log(file);
}
const registry = { format: "iwaks-registry", version: 1, name: repo.name, extensions: packages.map((p) => p.entry) };
writeFileSync(at("registry.json"), `${JSON.stringify(registry, null, 2)}\n`);
