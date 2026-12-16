// VSIX container helpers for the reproducible-build gate (PR12).
//
// `vsce package` writes a ZIP whose local/central headers carry file mtimes, so
// the raw `.vsix` bytes differ between two clean builds even when every input
// and every entry is identical. The release manifest therefore records two
// values:
//
// - `sha256`: the raw container bytes (what was uploaded);
// - `contentHash`: sha256 over the sorted `entry name + entry sha256` list, so
//   it is independent of ZIP timestamps, compression order and compression
//   level;
// - `repackedSha256`: the hash of a deterministic store-only repack (fixed DOS
//   timestamp, sorted entries, no compression), which is byte-identical across
//   clean builds of the same content.
//
// `readZipEntries` supports the two methods vsce emits (store and deflate).
// The writer emits store only, so its bytes depend on no zlib version.
import crypto from "node:crypto";
import fs from "node:fs";
import { inflateRawSync } from "node:zlib";

const EOCD_SIGNATURE = 0x06054b50;
const CENTRAL_SIGNATURE = 0x02014b50;
const LOCAL_SIGNATURE = 0x04034b50;
const DOS_DATE_1980_01_01 = 0x0021;
const DOS_TIME_MIDNIGHT = 0x0000;
const UTF8_FLAG = 0x0800;

function sha256(buffer) {
  return crypto.createHash("sha256").update(buffer).digest("hex");
}

/** Locale-independent ordering: the hash must not depend on the host locale. */
function compareText(left, right) {
  return left < right ? -1 : left > right ? 1 : 0;
}

function findEocd(buffer) {
  const start = Math.max(0, buffer.length - 0xffff - 22);
  for (let offset = buffer.length - 22; offset >= start; offset -= 1) {
    if (buffer.readUInt32LE(offset) === EOCD_SIGNATURE) {
      return offset;
    }
  }
  throw new Error("not a ZIP container: end-of-central-directory record not found");
}

/**
 * Reads every entry of a ZIP into memory.
 * @param {Buffer} buffer
 * @returns {Array<{name: string, data: Buffer}>}
 */
export function readZipEntries(buffer) {
  const eocd = findEocd(buffer);
  const total = buffer.readUInt16LE(eocd + 10);
  const centralOffset = buffer.readUInt32LE(eocd + 16);
  const entries = [];
  let cursor = centralOffset;
  for (let index = 0; index < total; index += 1) {
    if (buffer.readUInt32LE(cursor) !== CENTRAL_SIGNATURE) {
      throw new Error(`bad central-directory signature at entry ${index}`);
    }
    const method = buffer.readUInt16LE(cursor + 10);
    const compressedSize = buffer.readUInt32LE(cursor + 20);
    const uncompressedSize = buffer.readUInt32LE(cursor + 24);
    const nameLength = buffer.readUInt16LE(cursor + 28);
    const extraLength = buffer.readUInt16LE(cursor + 30);
    const commentLength = buffer.readUInt16LE(cursor + 32);
    const localOffset = buffer.readUInt32LE(cursor + 42);
    const name = buffer.subarray(cursor + 46, cursor + 46 + nameLength).toString("utf8");
    cursor += 46 + nameLength + extraLength + commentLength;

    if (buffer.readUInt32LE(localOffset) !== LOCAL_SIGNATURE) {
      throw new Error(`bad local-header signature for ${name}`);
    }
    const localNameLength = buffer.readUInt16LE(localOffset + 26);
    const localExtraLength = buffer.readUInt16LE(localOffset + 28);
    const dataStart = localOffset + 30 + localNameLength + localExtraLength;
    const compressed = buffer.subarray(dataStart, dataStart + compressedSize);
    let data;
    if (method === 0) {
      data = Buffer.from(compressed);
    } else if (method === 8) {
      data = inflateRawSync(compressed);
    } else {
      throw new Error(`unsupported ZIP method ${method} for ${name}`);
    }
    if (data.length !== uncompressedSize) {
      throw new Error(
        `ZIP entry ${name} declares ${uncompressedSize} bytes but expands to ${data.length}`
      );
    }
    entries.push({ name, data });
  }
  return entries;
}

/**
 * Timestamp- and compression-independent content hash of a ZIP entry list.
 * @param {Array<{name: string, data: Buffer}>} entries
 */
export function contentHashOfEntries(entries) {
  const hash = crypto.createHash("sha256");
  for (const entry of [...entries].sort((left, right) => compareText(left.name, right.name))) {
    hash.update(entry.name, "utf8");
    hash.update("\0");
    hash.update(sha256(entry.data));
    hash.update("\n");
  }
  return hash.digest("hex");
}

/** Reads a `.vsix` and returns its content hash. */
export function vsixContentHash(file) {
  return contentHashOfEntries(readZipEntries(fs.readFileSync(file)));
}

const CRC_TABLE = (() => {
  const table = new Uint32Array(256);
  for (let index = 0; index < 256; index += 1) {
    let value = index;
    for (let bit = 0; bit < 8; bit += 1) {
      value = value & 1 ? 0xedb88320 ^ (value >>> 1) : value >>> 1;
    }
    table[index] = value >>> 0;
  }
  return table;
})();

function crc32(buffer) {
  let crc = 0xffffffff;
  for (const byte of buffer) {
    crc = CRC_TABLE[(crc ^ byte) & 0xff] ^ (crc >>> 8);
  }
  return (crc ^ 0xffffffff) >>> 0;
}

/**
 * Writes a deterministic, store-only ZIP: sorted entries, fixed 1980-01-01
 * timestamp, fixed permissions and no compression. Two runs over the same
 * entries produce identical bytes.
 * @param {Array<{name: string, data: Buffer}>} entries
 * @returns {Buffer}
 */
export function deterministicZipBuffer(entries) {
  const sorted = [...entries].sort((left, right) => compareText(left.name, right.name));
  const locals = [];
  const centrals = [];
  let offset = 0;
  for (const entry of sorted) {
    const name = Buffer.from(entry.name, "utf8");
    const data = entry.data;
    const crc = crc32(data);

    const local = Buffer.alloc(30);
    local.writeUInt32LE(LOCAL_SIGNATURE, 0);
    local.writeUInt16LE(20, 4);
    local.writeUInt16LE(UTF8_FLAG, 6);
    local.writeUInt16LE(0, 8); // store
    local.writeUInt16LE(DOS_TIME_MIDNIGHT, 10);
    local.writeUInt16LE(DOS_DATE_1980_01_01, 12);
    local.writeUInt32LE(crc, 14);
    local.writeUInt32LE(data.length, 18);
    local.writeUInt32LE(data.length, 22);
    local.writeUInt16LE(name.length, 26);
    local.writeUInt16LE(0, 28);
    locals.push(local, name, data);

    const central = Buffer.alloc(46);
    central.writeUInt32LE(CENTRAL_SIGNATURE, 0);
    central.writeUInt16LE(20, 4); // version made by
    central.writeUInt16LE(20, 6); // version needed
    central.writeUInt16LE(UTF8_FLAG, 8);
    central.writeUInt16LE(0, 10); // store
    central.writeUInt16LE(DOS_TIME_MIDNIGHT, 12);
    central.writeUInt16LE(DOS_DATE_1980_01_01, 14);
    central.writeUInt32LE(crc, 16);
    central.writeUInt32LE(data.length, 20);
    central.writeUInt32LE(data.length, 24);
    central.writeUInt16LE(name.length, 28);
    central.writeUInt16LE(0, 30); // extra
    central.writeUInt16LE(0, 32); // comment
    central.writeUInt16LE(0, 34); // disk start
    central.writeUInt16LE(0, 36); // internal attributes
    central.writeUInt32LE((0o100644 << 16) >>> 0, 38); // regular file, 0644
    central.writeUInt32LE(offset, 42);
    centrals.push(central, name);

    offset += local.length + name.length + data.length;
  }
  const centralSize = centrals.reduce((sum, part) => sum + part.length, 0);
  const eocd = Buffer.alloc(22);
  eocd.writeUInt32LE(EOCD_SIGNATURE, 0);
  eocd.writeUInt16LE(0, 4);
  eocd.writeUInt16LE(0, 6);
  eocd.writeUInt16LE(sorted.length, 8);
  eocd.writeUInt16LE(sorted.length, 10);
  eocd.writeUInt32LE(centralSize, 12);
  eocd.writeUInt32LE(offset, 16);
  eocd.writeUInt16LE(0, 20);
  return Buffer.concat([...locals, ...centrals, eocd]);
}

/** The sha256 of the deterministic repack of a `.vsix`. */
export function repackedSha256(file) {
  return sha256(deterministicZipBuffer(readZipEntries(fs.readFileSync(file))));
}

/** Writes the deterministic repack and returns its sha256. */
export function writeDeterministicZip(entries, out) {
  const buffer = deterministicZipBuffer(entries);
  fs.writeFileSync(out, buffer);
  return sha256(buffer);
}

export { sha256 as sha256Buffer };
