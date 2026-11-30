#!/usr/bin/env bash
# Exercise the release verifier with synthetic AABs built using Android SDK tools.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
bundletool=$(cd "$(dirname "${BUNDLETOOL_JAR:?Set BUNDLETOOL_JAR}")" && pwd)/$(basename "$BUNDLETOOL_JAR")
sdk=${ANDROID_HOME:?Set ANDROID_HOME}
build_tools="$sdk/build-tools/36.0.0"
ndk=${ANDROID_NDK_HOME:?Set ANDROID_NDK_HOME}
clang=("$ndk"/toolchains/llvm/prebuilt/*/bin/aarch64-linux-android26-clang)
fixture=$(mktemp -d)
trap 'rm -rf "$fixture"' EXIT
cd "$fixture"

umask 077
export QUANT_FIXTURE_PASSWORD=disposable-fixture
keytool -genkeypair -storetype PKCS12 -keystore fixture.p12 -storepass:env QUANT_FIXTURE_PASSWORD \
    -alias fixture -keyalg RSA -keysize 2048 -validity 1 -dname 'CN=Quant Bundle Fixture'
fingerprint=$(keytool -exportcert -keystore fixture.p12 -storepass:env QUANT_FIXTURE_PASSWORD \
    -alias fixture | shasum -a 256 | cut -d ' ' -f 1)

mkdir -p base/{assets,dex,lib/arm64-v8a,manifest}
printf '%s\n' 'final class Fixture {}' > Fixture.java
javac --release 8 Fixture.java
"$build_tools/d8" --output base/dex Fixture.class
printf 'int fixture(void) { return 0; }\n' | "${clang[0]}" -shared -x c - \
    -o base/lib/arm64-v8a/libleptoskit_bridge_jni.so
printf '\000asm\001\000\000\000' > app.wasm
gzip -n -c app.wasm > app.wasm.gz
wasm_hash=$(shasum -a 256 app.wasm | cut -d ' ' -f 1)
gzip_size=$(wc -c < app.wasm.gz)
manifest=$(printf '{"format_version":1,"app":"quant","version":"0.1.0","entry":"app.wasm","files":[{"path":"app.wasm","hash":"%s","size":8,"compressed_size":%d}]}' \
    "$wasm_hash" "$gzip_size")
perl -e 'print "LKB1", pack("Q<", length $ARGV[0]), $ARGV[0]' "$manifest" > base/assets/app.lkb
cat app.wasm.gz >> base/assets/app.lkb
printf '{}\n' > base/assets/codepush.json

make_bundle() {
    local target=$1 code=$2 min=$3 output=$4 debuggable=$5
    local watch_feature='' watch_components='' activity=dev.leptoskit.quant.MainActivity
    if [[ $target == wearos ]]; then
        activity=dev.leptoskit.quant.wearos.MainActivity
        watch_feature='<uses-feature android:name="android.hardware.type.watch" android:required="true"/>'
        watch_components='
            <meta-data android:name="com.google.android.wearable.standalone" android:value="true"/>
            <service android:name="dev.leptoskit.quant.wearos.TileService"/>
            <service android:name="dev.leptoskit.quant.wearos.ComplicationDataSource"/>'
    fi
    cat > AndroidManifest.xml << EOF
<manifest xmlns:android="http://schemas.android.com/apk/res/android" package="dev.leptoskit.quant">
    $watch_feature
    <application android:debuggable="$debuggable">
        <activity android:name="$activity"/>
        $watch_components
    </application>
</manifest>
EOF
    "$build_tools/aapt2" link --proto-format -I "$sdk/platforms/android-36/android.jar" \
        --manifest AndroidManifest.xml --min-sdk-version "$min" --target-sdk-version 36 \
        --version-code "$code" --version-name 0.1.0 -o linked.apk
    unzip -p linked.apk AndroidManifest.xml > base/manifest/AndroidManifest.xml
    unzip -p linked.apk resources.pb > base/resources.pb
    rm -f base.zip
    (cd base && zip -q -r ../base.zip .)
    java -jar "$bundletool" build-bundle --modules=base.zip --output="$output"
}

sign() {
    jarsigner -keystore fixture.p12 -storepass:env QUANT_FIXTURE_PASSWORD "$1" fixture
}

verify() {
    java -cp "$bundletool" "$root/scripts/VerifyAndroidBundle.java" "$1" "$2" "$3" "${4:-$fingerprint}"
}

reject() {
    local reason=$1
    shift
    if verify "$@" > rejection.log 2>&1 || ! grep -F "$reason" rejection.log; then
        cat rejection.log >&2
        printf 'Expected rejection containing %s\n' "$reason" >&2
        exit 1
    fi
}

make_bundle android 101 26 phone.aab false
make_bundle wearos 102 30 watch.aab false
reject 'Expected one verified signer' android phone.aab 101
sign phone.aab
sign watch.aab
verify android phone.aab 101
verify wearos watch.aab 102
reject 'Unexpected signing certificate' android phone.aab 101 "$(printf '%064d' 0)"
reject 'Unexpected versionCode' wearos watch.aab 101
reject 'Unexpected minSdkVersion' android watch.aab 102
reject 'Expected a Play version code' android phone.aab 2100000001
make_bundle android 102 30 no-watch-feature.aab false
sign no-watch-feature.aab
reject 'Wear OS requires the watch hardware feature' wearos no-watch-feature.aab 102

cp phone.aab unsigned-entry.aab
printf '%s\n' 'unsigned addition' > unsigned.txt
zip -q unsigned-entry.aab unsigned.txt
reject 'Expected one verified signer for unsigned.txt' android unsigned-entry.aab 101

make_bundle android 101 26 debug.aab true
sign debug.aab
reject 'Bundle is debuggable' android debug.aab 101

rm base/assets/app.lkb
make_bundle android 101 26 incomplete.aab false
sign incomplete.aab
reject 'Missing or truncated base/assets/app.lkb' android incomplete.aab 101

perl -e 'print "LKB1", pack("Q<", length $ARGV[0]), $ARGV[0]' "$manifest" > base/assets/app.lkb
make_bundle android 101 26 truncated.aab false
sign truncated.aab
reject 'Truncated guest file app.wasm' android truncated.aab 101

cp phone.aab missing-bridge.aab
zip -qd missing-bridge.aab base/lib/arm64-v8a/libleptoskit_bridge_jni.so
reject 'Missing or truncated base/lib/arm64-v8a/libleptoskit_bridge_jni.so' android missing-bridge.aab 101
