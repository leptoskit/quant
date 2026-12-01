import { asset } from "@kit.AssetStoreKit";
import type { BusinessError } from "@kit.BasicServicesKit";
import { cryptoFramework } from "@kit.CryptoArchitectureKit";
import type { NativeCall, NativePlugin } from "../plugins";
import {
  INVALID_ARGUMENT,
  NATIVE,
  PERMISSION_DENIED,
  PluginError,
  TOO_LARGE,
  UNAVAILABLE,
} from "../plugins";

// leptoskit_plugin_secure_store: little-endian u32 lengths, then field bytes.
const GET = 0;
const SET = 1;
const DELETE = 2;
const MAX_NAME_BYTES = 128;
const NAME_BYTE = /[A-Za-z0-9._-]/;
// Asset Store accepts 1-1024 bytes. A format byte preserves empty values
// within the same record and lets a single add atomically replace the value.
const MAX_ASSET_BYTES = 1024;
const MAX_SECRET_BYTES = MAX_ASSET_BYTES - 1;
const ASSET_FORMAT = 1;
const ALIAS_NAMESPACE = Uint8Array.of(0x51, 0x53, 0x53, 0x01); // Quant secure store v1

function readField(input: DataView, offset: number): Uint8Array {
  if (offset + 4 > input.byteLength) {
    throw new PluginError(INVALID_ARGUMENT);
  }

  const size = input.getUint32(offset, true);
  const start = offset + 4;

  if (size > input.byteLength - start) {
    throw new PluginError(INVALID_ARGUMENT);
  }

  return new Uint8Array(input.buffer, start, size);
}

function validateName(bytes: Uint8Array): void {
  if (bytes.length === 0 || bytes.length > MAX_NAME_BYTES) {
    throw new PluginError(INVALID_ARGUMENT);
  }

  for (const byte of bytes) {
    if (!NAME_BYTE.test(String.fromCharCode(byte))) {
      throw new PluginError(INVALID_ARGUMENT);
    }
  }
}

/** Stores guest credentials as app-local assets with device sync disabled. */
export class SecureStorePlugin implements NativePlugin {
  readonly name = "secure-store";
  readonly methods: number[] = [GET, SET, DELETE];

  async invoke(call: NativeCall): Promise<ArrayBuffer> {
    if (!this.methods.includes(call.method)) {
      throw new PluginError(UNAVAILABLE);
    }

    const input = new DataView(call.payload);
    const service = readField(input, 0);
    validateName(service);
    const key = readField(input, service.byteOffset + service.byteLength);
    validateName(key);
    const namesEnd = key.byteOffset + key.byteLength;
    const secret = call.method === SET ? readField(input, namesEnd) : undefined;

    if (secret !== undefined && secret.byteLength > MAX_SECRET_BYTES) {
      throw new PluginError(TOO_LARGE);
    }

    const end = secret === undefined ? namesEnd : secret.byteOffset + secret.byteLength;

    if (end !== input.byteLength) {
      throw new PluginError(INVALID_ARGUMENT);
    }

    let stored: Uint8Array | undefined;
    try {
      // Aliases are visible metadata. Hash only the two length-framed names.
      const digest = cryptoFramework.createMd("SHA256");
      digest.updateSync({ data: ALIAS_NAMESPACE });
      digest.updateSync({ data: new Uint8Array(call.payload, 0, namesEnd) });
      const attributes: asset.AssetMap = new Map();
      attributes.set(asset.Tag.ALIAS, digest.digestSync().data);

      if (secret !== undefined) {
        stored = new Uint8Array(1 + secret.byteLength);
        stored[0] = ASSET_FORMAT;
        stored.set(secret, 1);
        attributes.set(asset.Tag.SECRET, stored);
        attributes.set(asset.Tag.ACCESSIBILITY, asset.Accessibility.DEVICE_FIRST_UNLOCKED);
        attributes.set(asset.Tag.SYNC_TYPE, asset.SyncType.NEVER);
        attributes.set(asset.Tag.CONFLICT_RESOLUTION, asset.ConflictResolution.OVERWRITE);
        await asset.add(attributes);
        return new ArrayBuffer(0);
      }

      if (call.method === DELETE) {
        await asset.remove(attributes);
        return new ArrayBuffer(0);
      }

      attributes.set(asset.Tag.RETURN_TYPE, asset.ReturnType.ALL);
      const results = await asset.query(attributes);
      const value = results[0]?.get(asset.Tag.SECRET);

      if (!(value instanceof Uint8Array)) {
        throw new PluginError(NATIVE);
      }

      stored = value;
      if (
        results.length !== 1 || stored[0] !== ASSET_FORMAT || stored.length > MAX_ASSET_BYTES
      ) {
        throw new PluginError(NATIVE);
      }

      const reply = new Uint8Array(4 + stored.length - 1);
      reply[0] = 1;
      reply.set(stored.subarray(1), 4);
      return reply.buffer;
    } catch (error) {
      // The bridge logs uncaught native errors. Translate only the code.
      switch ((error as BusinessError | undefined)?.code) {
        case 801: // HarmonyOS system capability is unsupported.
        case asset.ErrorCode.SERVICE_UNAVAILABLE:
        case asset.ErrorCode.UNSUPPORTED:
          throw new PluginError(UNAVAILABLE);
        case asset.ErrorCode.NOT_FOUND:
          if (call.method !== SET) {
            return new ArrayBuffer(call.method === GET ? 4 : 0);
          }
          throw new PluginError(NATIVE);
        case asset.ErrorCode.PERMISSION_DENIED:
        case asset.ErrorCode.NOT_SYSTEM_APPLICATION:
        case asset.ErrorCode.ACCESS_DENIED:
        case asset.ErrorCode.STATUS_MISMATCH:
          throw new PluginError(PERMISSION_DENIED);
        default:
          throw new PluginError(NATIVE);
      }
    } finally {
      stored?.fill(0);
    }
  }

  close(): void {}
}
