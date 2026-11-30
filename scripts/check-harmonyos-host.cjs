const assert = require("node:assert/strict");
const { existsSync, readFileSync } = require("node:fs");
const { join } = require("node:path");

const [target, root] = process.argv.slice(2);
assert(
  root && (target === "harmonyos" || target === "harmonyos-watch"),
  "Usage: node scripts/check-harmonyos-host.cjs <harmonyos|harmonyos-watch> <generated-project-root>",
);

const watch = target === "harmonyos-watch";
const host = join(root, "platforms/harmonyos");
const main = join(host, "entry/src/main");
const resources = join(main, "resources/base");
const appResources = join(host, "AppScope/resources/base");
const read = (path) => readFileSync(path, "utf8");
const json = (path) => JSON.parse(read(path));
const { module: manifest } = json(join(main, "module.json5"));

assert.deepEqual(manifest.deviceTypes, watch ? ["wearable"] : ["phone", "tablet"]);
assert.equal(manifest.mainElement, "EntryAbility");
const entry = manifest.abilities?.find(({ name }) => name === manifest.mainElement);
assert(entry, `Missing ability declaration for ${manifest.mainElement}`);
assert.equal(entry.exported, true);
assert(entry.skills.some(({ entities, actions }) =>
  entities.includes("entity.system.home") && actions.includes("ohos.want.action.home")
));
assert.equal(entry.icon, "$media:app_icon");
assert.equal(entry.label, "$string:app_name");
assert.equal(entry.startWindowIcon, entry.icon);
assert.equal(entry.startWindowBackground, "$color:start_window_background");
assert(existsSync(join(appResources, "media/app_icon.svg")));
assert(json(join(appResources, "element/string.json")).string.some(
  ({ name, value }) => name === "app_name" && value.trim(),
));
assert(json(join(resources, "element/color.json")).color.some(
  ({ name, value }) => name === "start_window_background" && /^#[\da-f]{6}$/i.test(value),
));
const ability = read(join(main, entry.srcEntry));
assert.match(ability, /export default class EntryAbility extends UIAbility\b/);
const page = ability.match(/stage\.loadContent\(['"]([^'"]+)['"]\)/)?.[1];
assert(page, "EntryAbility must load an ArkUI page");
assert.equal(manifest.pages, "$profile:main_pages");
assert(json(join(resources, "profile/main_pages.json")).src.includes(page));
assert.match(read(join(main, "ets", `${page}.ets`)), /nativePlugins\(context\)/);

const userPermissions = {
  READ_HEALTH_DATA: "permission_health",
  ACTIVITY_MOTION: "permission_motion",
  ACCESS_BLUETOOTH: "permission_bluetooth",
};
const permissions = manifest.requestPermissions.map(({ name, ...fields }) => {
  assert(name.startsWith("ohos.permission."));
  return [name.slice("ohos.permission.".length), fields];
});
assert.deepEqual(
  permissions.map(([name]) => name).sort(),
  [...Object.keys(userPermissions), "INTERNET", "KEEP_BACKGROUND_RUNNING"].sort(),
);
const strings = json(join(resources, "element/string.json")).string;
for (const [name, fields] of permissions) {
  const reason = userPermissions[name];
  if (reason) {
    assert.equal(fields.reason, `$string:${reason}`);
    assert.deepEqual(fields.usedScene, { abilities: [entry.name], when: "inuse" });
    assert(strings.some(({ name, value }) => name === reason && value.trim()), fields.reason);
  } else {
    assert.deepEqual(fields, {}, name);
  }
}

const generated = join(main, "ets/leptoskit");
const registrant = read(join(generated, "registrant.ts"));
const imports = [...registrant.matchAll(/import \{ \w+ as (Plugin\d+) \} from '(\.\/plugin_\d+\/\w+)';/g)];
const constructors = [...registrant.matchAll(/new (Plugin\d+)\(/g)].map(([, plugin]) => plugin);
assert.deepEqual(constructors, imports.map(([, plugin]) => plugin));
const plugins = imports.map(([, , source]) => {
  const name = read(join(generated, `${source}.ts`)).match(/readonly name = "([^"]+)"/)?.[1];
  assert(name, `Missing plugin name in ${source}`);
  return name;
});
assert.deepEqual(plugins, [
  ...(watch ? ["wearable"] : []), "health", "pedometer", "watch-sync", "ble", "battery", "thermal",
  "secure-store",
]);
const secureStore = imports.at(-1)[2];
assert.equal(
  read(join(generated, `${secureStore}.ts`)),
  read(join(root, "crates/quant_harmonyos_secure_store/harmonyos/SecureStorePlugin.ts")),
);

console.log(`${target}: ${manifest.deviceTypes.join(", ")} | ${entry.name} → ${page}`);
console.log(`  Permissions: ${permissions.map(([name, fields]) => `${name}${fields.usedScene ? " (inuse)" : ""}`).join(", ")}`);
console.log(`  ArkTS plugins: ${plugins.join(", ")}`);
