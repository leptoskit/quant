// Runs the generated adapter and Leptoskit dispatcher with Huawei's kit APIs
// replaced at the module boundary. Requires Node.js 22.15 or later.
const assert = require("node:assert/strict");
const { createHash } = require("node:crypto");
const { globSync } = require("node:fs");
const { registerHooks } = require("node:module");
const { resolve } = require("node:path");
const { before, test } = require("node:test");
const { pathToFileURL } = require("node:url");

const [root] = process.argv.slice(2);
assert(root, "Usage: node scripts/test-harmonyos-secure-store.cjs <generated-project-root>");
const generated = resolve(root, "platforms/harmonyos/entry/src/main/ets/leptoskit");
const [adapter] = globSync("plugin_*/SecureStorePlugin.ts", { cwd: generated });
assert(adapter, "Generate the HarmonyOS host before running the secure-store tests");

const Tag = {
  ALIAS: 1,
  SECRET: 2,
  ACCESSIBILITY: 3,
  SYNC_TYPE: 4,
  CONFLICT_RESOLUTION: 5,
  RETURN_TYPE: 6,
};
const ErrorCode = {
  PERMISSION_DENIED: 201,
  NOT_SYSTEM_APPLICATION: 202,
  SERVICE_UNAVAILABLE: 24000001,
  NOT_FOUND: 24000002,
  ACCESS_DENIED: 24000004,
  STATUS_MISMATCH: 24000005,
  UNSUPPORTED: 24000017,
};
const assets = new Map();
const spoolKey = Buffer.from(Array.from({ length: 32 }, (_, index) => index));
const wireSpoolKey = Buffer.from(spoolKey.toString("base64"));
let fault = 0;
let kitCalls = 0;

function assetError(code) {
  return Object.assign(new Error(wireSpoolKey.toString()), { code });
}

function assetAlias(attributes) {
  kitCalls += 1;
  if (fault) throw assetError(fault);
  const alias = attributes.get(Tag.ALIAS);
  assert(alias instanceof Uint8Array);
  assert.equal(alias.length, 32);
  return Buffer.from(alias).toString("hex");
}

exports.asset = {
  Tag,
  ErrorCode,
  Accessibility: { DEVICE_FIRST_UNLOCKED: 1 },
  SyncType: { NEVER: 0 },
  ConflictResolution: { OVERWRITE: 0 },
  ReturnType: { ALL: 0 },
  async add(attributes) {
    await Promise.resolve();
    const alias = assetAlias(attributes);
    const stored = attributes.get(Tag.SECRET);
    assert.deepEqual([...attributes.keys()].sort(), [1, 2, 3, 4, 5]);
    assert(stored instanceof Uint8Array);
    assert(stored.length >= 1 && stored.length <= 1024);
    assert.equal(attributes.get(Tag.ACCESSIBILITY), 1);
    assert.equal(attributes.get(Tag.SYNC_TYPE), 0);
    assert.equal(attributes.get(Tag.CONFLICT_RESOLUTION), 0);
    assets.set(alias, stored.slice());
  },
  async query(attributes) {
    await Promise.resolve();
    const alias = assetAlias(attributes);
    assert.equal(attributes.get(Tag.RETURN_TYPE), 0);
    if (!assets.has(alias)) throw assetError(ErrorCode.NOT_FOUND);
    return [new Map([[Tag.SECRET, assets.get(alias).slice()]])];
  },
  async remove(attributes) {
    await Promise.resolve();
    const alias = assetAlias(attributes);
    if (!assets.delete(alias)) throw assetError(ErrorCode.NOT_FOUND);
  },
};

exports.cryptoFramework = {
  createMd(algorithm) {
    assert.equal(algorithm, "SHA256");
    const hash = createHash("sha256");
    return {
      updateSync: ({ data }) => hash.update(data),
      digestSync: () => ({ data: new Uint8Array(hash.digest()) }),
    };
  },
};

let NativePlugins;
let SecureStorePlugin;

before(async () => {
  const hooks = registerHooks({
    resolve(specifier, context, next) {
      if (specifier === "@kit.AssetStoreKit" || specifier === "@kit.CryptoArchitectureKit") {
        return { url: pathToFileURL(__filename).href, shortCircuit: true };
      }
      return next(specifier === "../plugins" ? "../plugins.ts" : specifier, context);
    },
  });
  try {
    ({ NativePlugins } = await import(pathToFileURL(resolve(generated, "plugins.ts")).href));
    ({ SecureStorePlugin } = await import(pathToFileURL(resolve(generated, adapter)).href));
  } finally {
    hooks.deregister();
  }
});

const [GET, SET, DELETE] = [0, 1, 2];
const [OK, UNAVAILABLE, DENIED, INVALID, TOO_LARGE, NATIVE] = [0, 1, 2, 3, 5, 7];
const absent = [OK, Buffer.alloc(4)];
const ok = [OK, Buffer.alloc(0)];

function frame(...fields) {
  return Buffer.concat(fields.map((value) => {
    const bytes = Buffer.from(value);
    const length = Buffer.alloc(4);
    length.writeUInt32LE(bytes.length);
    return Buffer.concat([length, bytes]);
  }));
}

const request = (...fields) => frame("dev.leptoskit.quant", "spool-key", ...fields);
const present = (bytes) => [OK, Buffer.concat([Buffer.from([1, 0, 0, 0]), bytes])];
const failure = (code) => [code, Buffer.alloc(0)];

function call(method, payload = request()) {
  return new Promise((done) => {
    const dispatcher = new NativePlugins((_, code, bytes) => {
      dispatcher.close();
      done([code, Buffer.from(bytes)]);
    });
    dispatcher.add(1, new SecureStorePlugin());
    dispatcher.start(1, 1, method, Uint8Array.from(payload).buffer);
  });
}

test("spool key survives new plugin instances, replacement and deletion", async () => {
  assert.deepEqual(await call(GET), absent);
  assert.deepEqual(await call(DELETE), ok);
  assert.deepEqual(await call(SET, request(wireSpoolKey)), ok);
  const reply = await call(GET);
  assert.deepEqual(reply, present(wireSpoolKey));
  assert.deepEqual(Buffer.from(reply[1].subarray(4).toString(), "base64"), spoolKey);

  const replacement = Buffer.alloc(32, 255);
  assert.deepEqual(await call(SET, request(replacement)), ok);
  assert.deepEqual(await call(GET), present(replacement));
  assert.equal(assets.size, 1);
  const alias = createHash("sha256").update(Buffer.from([0x51, 0x53, 0x53, 1])).update(request())
    .digest("hex");
  assert(assets.has(alias));
  assert.deepEqual(await call(DELETE), ok);
  assert.deepEqual(await call(DELETE), ok);
  assert.deepEqual(await call(GET), absent);
});

test("separate names, maximum names and empty values remain distinct", async () => {
  assert.deepEqual(await call(SET, frame("ab", "c", "")), ok);
  assert.deepEqual(await call(SET, frame("a", "bc", "second")), ok);
  const value = Buffer.alloc(1023, 255);
  const service = "s".repeat(128);
  const key = "k".repeat(128);
  assert.deepEqual(await call(SET, frame(service, key, value)), ok);
  assert.deepEqual(await call(GET, frame(service, key)), present(value));
  assert.deepEqual(await call(GET, frame("ab", "c")), present(Buffer.alloc(0)));
  assert.deepEqual(await call(GET, frame("a", "bc")), present(Buffer.from("second")));
});

test("malformed and over-limit requests leave Asset Store untouched", async () => {
  const callsBefore = kitCalls;
  for (
    const [method, payload, code] of [
      [99, request(), UNAVAILABLE],
      [GET, Buffer.from([255, 255, 255, 255]), INVALID],
      [GET, frame("", "spool-key"), INVALID],
      [GET, frame("valid", "x\n"), INVALID],
      [DELETE, frame("valid", "k".repeat(129)), INVALID],
      [DELETE, Buffer.concat([request(), Buffer.from([0])]), INVALID],
      [SET, request(), INVALID],
      [SET, request("test").subarray(0, -1), INVALID],
      [SET, request(Buffer.alloc(1024)), TOO_LARGE],
    ]
  ) {
    assert.deepEqual(await call(method, payload), failure(code));
  }
  assert.equal(kitCalls, callsBefore);
});

test("denial, unavailable storage and unexpected errors stay failures", async (context) => {
  const logs = context.mock.method(console, "error", () => {});
  assert.deepEqual(await call(SET, request(wireSpoolKey)), ok);
  try {
    for (
      const [code, status] of [
        [ErrorCode.PERMISSION_DENIED, DENIED],
        [ErrorCode.ACCESS_DENIED, DENIED],
        [ErrorCode.STATUS_MISMATCH, DENIED],
        [ErrorCode.SERVICE_UNAVAILABLE, UNAVAILABLE],
        [ErrorCode.UNSUPPORTED, UNAVAILABLE],
        [801, UNAVAILABLE],
        [24000007, NATIVE],
      ]
    ) {
      fault = code;
      assert.deepEqual(await call(GET), failure(status));
      assert.deepEqual(await call(SET, request("replacement")), failure(status));
      assert.deepEqual(await call(DELETE), failure(status));
    }
  } finally {
    fault = 0;
  }
  assert.equal(logs.mock.callCount(), 0);
  assert.deepEqual(await call(GET), present(wireSpoolKey));
});
