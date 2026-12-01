import com.google.gson.JsonParser;
import java.io.ByteArrayInputStream;
import java.io.File;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.security.DigestInputStream;
import java.security.MessageDigest;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashSet;
import java.util.HexFormat;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Set;
import java.util.jar.JarEntry;
import java.util.jar.JarFile;
import java.util.regex.Pattern;
import java.util.zip.GZIPInputStream;
import javax.xml.parsers.DocumentBuilderFactory;
import org.w3c.dom.Element;
import org.w3c.dom.Node;

class VerifyAndroidBundle {
    private static final String PACKAGE = "dev.leptoskit.quant";
    private static final String ANDROID = "http://schemas.android.com/apk/res/android";
    private static final String WATCH_FEATURE = "android.hardware.type.watch";
    private static final String STANDALONE = "com.google.android.wearable.standalone";
    private static final String WEAR_BIND_PERMISSION = "com.google.android.wearable.permission.";
    private static final String COMPLICATION = "android.support.wearable.complications.";
    private static final Map<String, String> ENROLLMENT_URI = Map.of("scheme", "quant", "host", "link");
    private static final String GUEST = "base/assets/app.lkb";
    private static final String ABI = "arm64-v8a";
    private static final String BRIDGE = "base/lib/" + ABI + "/libleptoskit_bridge_jni.so";
    private static final int MAX_GUEST_BYTES = 32 * 1024 * 1024;
    private static final Pattern SIGNATURE_METADATA =
            Pattern.compile("META-INF/(MANIFEST\\.MF|[^/]+\\.(SF|RSA|DSA|EC))", Pattern.CASE_INSENSITIVE);
    private static final HexFormat HEX = HexFormat.of();

    public static void main(String[] args) {
        try {
            require(args.length == 4,
                    "Usage: java -cp BUNDLETOOL.jar scripts/VerifyAndroidBundle.java android|wearos APP.aab VERSION_CODE CERT_SHA256");
            require(args[0].equals("android") || args[0].equals("wearos"), "Expected android or wearos");
            boolean watch = args[0].equals("wearos");
            Path bundle = Path.of(args[1]);
            require(bundle.toString().endsWith(".aab") && Files.isRegularFile(bundle), "Expected a readable .aab");
            require(args[2].matches("[1-9][0-9]{0,9}") && Long.parseLong(args[2]) <= 2_100_000_000L,
                    "Expected a Play version code from 1 to 2100000000");
            String fingerprint = args[3].replace(":", "").toLowerCase(Locale.ROOT);
            require(fingerprint.matches("[0-9a-f]{64}"), "Expected a certificate SHA-256 fingerprint");

            Path snapshot = Files.createTempFile("quant-verify-", ".aab");
            var digest = MessageDigest.getInstance("SHA-256");
            String versionName;
            try {
                // Bind every check and the reported hash to the same bytes.
                try (var contents = new DigestInputStream(Files.newInputStream(bundle), digest);
                     var copy = Files.newOutputStream(snapshot)) {
                    contents.transferTo(copy);
                }
                String guestVersion = verifyArchive(snapshot.toFile(), fingerprint);
                bundletool(snapshot, "validate");
                byte[] xml = bundletool(snapshot, "dump", "manifest", "--module=base");
                versionName = verifyManifest(xml, watch, args[2]);
                require(guestVersion.equals(versionName), "Guest version does not match the app versionName");
            } finally {
                Files.deleteIfExists(snapshot);
            }
            System.out.printf(
                    "Verified %s AAB: package=%s version=%s code=%s minSdk=%d targetSdk=36 debuggable=false abi=%s guest=app.wasm%n"
                    + "certificateSHA256=%s%nartifactSHA256=%s%n",
                    args[0], PACKAGE, versionName, args[2], watch ? 30 : 26, ABI, fingerprint,
                    HEX.formatHex(digest.digest()));
        } catch (Exception e) {
            System.err.println("Bundle verification failed: " + e.getMessage());
            System.exit(1);
        }
    }

    private static String verifyArchive(File bundle, String fingerprint) throws Exception {
        var digest = MessageDigest.getInstance("SHA-256");
        Set<String> files = new HashSet<>();
        try (var jar = new JarFile(bundle, true)) {
            for (var entries = jar.entries(); entries.hasMoreElements(); ) {
                JarEntry entry = entries.nextElement();
                String name = entry.getName();
                require(files.add(name), "Duplicate archive entry " + name);
                if (entry.isDirectory() || SIGNATURE_METADATA.matcher(name).matches()) {
                    continue;
                }
                try (InputStream contents = jar.getInputStream(entry)) {
                    // JarFile verifies the entry and exposes its signers only after EOF.
                    contents.transferTo(OutputStream.nullOutputStream());
                }
                var signers = entry.getCodeSigners();
                require(signers != null && signers.length == 1, "Expected one verified signer for " + name);
                var certificate = signers[0].getSignerCertPath().getCertificates().get(0);
                require(fingerprint.equals(HEX.formatHex(digest.digest(certificate.getEncoded()))),
                        "Unexpected signing certificate for " + name);
                if (name.matches("[^/]+/lib/[^/]+/[^/]+\\.so")) {
                    require(name.split("/")[2].equals(ABI), "Unexpected native ABI in " + name);
                    byte[] elf = header(jar, name, 64);
                    require(elf[0] == 0x7f && elf[1] == 'E' && elf[2] == 'L' && elf[3] == 'F'
                                    && elf[4] == 2 && elf[5] == 1 && elf[16] == 3 && elf[17] == 0
                                    && elf[18] == (byte) 183 && elf[19] == 0 && entry.getSize() > 64,
                            "Expected an AArch64 ELF library in " + name);
                }
            }
            header(jar, BRIDGE, 64);
            header(jar, "base/dex/classes.dex", 8);
            header(jar, "base/assets/codepush.json", 2);
            return verifyGuest(jar);
        }
    }

    private static String verifyGuest(JarFile jar) throws Exception {
        var header = ByteBuffer.wrap(header(jar, GUEST, 12)).order(ByteOrder.LITTLE_ENDIAN);
        byte[] magic = new byte[4];
        header.get(magic);
        require(Arrays.equals(magic, "LKB1".getBytes(StandardCharsets.US_ASCII)), "Expected an LKB1 guest container");
        long manifestSize = header.getLong();
        require(manifestSize > 0 && manifestSize <= 1024 * 1024, "Invalid guest manifest size");
        var entry = jar.getJarEntry(GUEST);
        require(entry.getSize() <= MAX_GUEST_BYTES, "Guest container exceeds 32 MiB");
        try (var contents = jar.getInputStream(entry)) {
            contents.skipNBytes(12);
            byte[] json = contents.readNBytes((int) manifestSize);
            require(json.length == manifestSize, "Truncated guest manifest");
            var manifest = JsonParser.parseString(new String(json, StandardCharsets.UTF_8)).getAsJsonObject();
            require(manifest.get("format_version").getAsInt() == 1 && manifest.get("app").getAsString().equals("quant")
                            && manifest.get("entry").getAsString().equals("app.wasm"),
                    "Unexpected guest manifest");
            var digest = MessageDigest.getInstance("SHA-256");
            var files = manifest.getAsJsonArray("files");
            require(files.size() <= 4096, "Too many files in guest container");
            Set<String> paths = new HashSet<>();
            long bytesLeft = MAX_GUEST_BYTES;
            for (var value : files) {
                var file = value.getAsJsonObject();
                String path = file.get("path").getAsString();
                require(paths.add(path), "Duplicate guest file " + path);
                long compressedSize = file.get("compressed_size").getAsLong();
                long size = file.get("size").getAsLong();
                require(compressedSize > 0 && compressedSize <= entry.getSize() && size >= 0 && size <= bytesLeft,
                        "Invalid guest file size for " + path);
                byte[] compressed = contents.readNBytes((int) compressedSize);
                require(compressed.length == compressedSize, "Truncated guest file " + path);
                try (var gzip = new GZIPInputStream(new ByteArrayInputStream(compressed))) {
                    byte[] payload = gzip.readNBytes((int) size + 1);
                    require(payload.length == size && HEX.formatHex(digest.digest(payload)).equals(file.get("hash").getAsString()),
                            "Invalid guest file " + path);
                    if (path.equals("app.wasm")) {
                        byte[] wasmHeader = {0, 'a', 's', 'm', 1, 0, 0, 0};
                        require(payload.length >= wasmHeader.length
                                        && Arrays.equals(wasmHeader, 0, 8, payload, 0, 8),
                                "Invalid guest Wasm header");
                    }
                }
                bytesLeft -= size;
            }
            require(paths.contains("app.wasm") && contents.read() == -1, "Guest container has missing or extra data");
            return manifest.get("version").getAsString();
        }
    }

    private static byte[] header(JarFile jar, String name, int length) throws Exception {
        var entry = jar.getJarEntry(name);
        require(entry != null && !entry.isDirectory() && entry.getSize() >= length,
                "Missing or truncated " + name);
        try (var contents = jar.getInputStream(entry)) {
            byte[] header = contents.readNBytes(length);
            require(header.length == length, "Truncated " + name);
            return header;
        }
    }

    private static byte[] bundletool(Path bundle, String... arguments) throws Exception {
        var command = new ArrayList<>(List.of(
                Path.of(System.getProperty("java.home"), "bin", "java").toString(),
                "-cp", System.getProperty("java.class.path"), "com.android.tools.build.bundletool.BundleToolMain"));
        command.addAll(List.of(arguments));
        command.add("--bundle=" + bundle.toAbsolutePath());
        var process = new ProcessBuilder(command).redirectError(ProcessBuilder.Redirect.INHERIT).start();
        byte[] output = process.getInputStream().readAllBytes();
        require(process.waitFor() == 0, "bundletool " + String.join(" ", arguments) + " failed");
        return output;
    }

    private static String verifyManifest(byte[] xml, boolean watch, String versionCode) throws Exception {
        var factory = DocumentBuilderFactory.newInstance();
        factory.setNamespaceAware(true);
        factory.setFeature("http://apache.org/xml/features/disallow-doctype-decl", true);
        Element root = factory.newDocumentBuilder().parse(new ByteArrayInputStream(xml)).getDocumentElement();
        require(root.getTagName().equals("manifest") && root.getAttribute("package").equals(PACKAGE),
                "Unexpected package ID");
        require(attr(root, "versionCode").equals(versionCode) && attr(root, "versionCodeMajor").isEmpty(),
                "Unexpected versionCode");
        String versionName = attr(root, "versionName");
        require(!versionName.isBlank(), "Missing versionName");
        Element sdk = child(root, "uses-sdk", null);
        require(sdk != null && attr(sdk, "minSdkVersion").equals(watch ? "30" : "26")
                        && attr(sdk, "targetSdkVersion").equals("36"),
                "Unexpected minSdkVersion or targetSdkVersion");

        Element application = child(root, "application", null);
        require(application != null, "Missing application");
        require(Set.of("", "false").contains(attr(application, "debuggable")), "Bundle is debuggable");
        require(Set.of("", "false").contains(attr(application, "testOnly")), "Bundle is test-only");
        require(enabled(application), "Application is disabled");
        Element feature = child(root, "uses-feature", WATCH_FEATURE);
        Element standalone = child(application, "meta-data", STANDALONE);
        if (watch) {
            require(feature != null && Set.of("", "true").contains(attr(feature, "required")),
                    "Wear OS requires the watch hardware feature");
            require(standalone != null && attr(standalone, "value").equals("true"),
                    "Wear OS must declare standalone=true");
            String namespace = PACKAGE + ".wearos.";
            require(child(application, "activity", namespace + "MainActivity") != null, "Missing watch activity");
            verifyWatchService(application, namespace + "TileService", "BIND_TILE_PROVIDER",
                    "androidx.wear.tiles.action.BIND_TILE_PROVIDER");
            Element complication = verifyWatchService(application, namespace + "ComplicationDataSource",
                    "BIND_COMPLICATION_PROVIDER", COMPLICATION + "ACTION_COMPLICATION_UPDATE_REQUEST");
            verifyComplicationMetadata(complication);
        } else {
            require(feature == null && standalone == null, "Phone bundle declares Wear OS targeting");
            Element activity = child(application, "activity", PACKAGE + ".MainActivity");
            require(activity != null, "Missing phone activity");
            require(enabled(activity) && attr(activity, "exported").equals("true"),
                    "Phone enrollment activity must be enabled and exported");
            require(attr(application, "permission").isEmpty() && attr(activity, "permission").isEmpty(),
                    "Phone enrollment activity must be accessible without a permission");
            require(children(activity, "intent-filter").stream().anyMatch(VerifyAndroidBundle::isEnrollmentFilter),
                    "Phone enrollment activity requires a VIEW/BROWSABLE/DEFAULT filter for quant://link");
        }
        return versionName;
    }

    private static boolean isEnrollmentFilter(Element filter) {
        if (child(filter, "action", "android.intent.action.VIEW") == null
                || child(filter, "category", "android.intent.category.BROWSABLE") == null
                || child(filter, "category", "android.intent.category.DEFAULT") == null
                || child(filter, "uri-relative-filter-group", null) != null) {
            return false;
        }
        // Android combines data declarations within a filter. Quant's enrollment URI
        // needs only a scheme and host, with no MIME type, port or path restrictions.
        Set<String> uriParts = new HashSet<>();
        for (Element data : children(filter, "data")) {
            var attributes = data.getAttributes();
            for (int i = 0; i < attributes.getLength(); i++) {
                Node attribute = attributes.item(i);
                if (!ANDROID.equals(attribute.getNamespaceURI())) {
                    continue;
                }
                String part = attribute.getLocalName();
                if (!attribute.getNodeValue().equals(ENROLLMENT_URI.get(part))) {
                    return false;
                }
                uriParts.add(part);
            }
        }
        return uriParts.equals(ENROLLMENT_URI.keySet());
    }

    private static Element verifyWatchService(Element application, String name, String permission, String action) {
        Element service = child(application, "service", name);
        require(service != null, "Missing Wear OS service " + name);
        require(enabled(service) && attr(service, "exported").equals("true"),
                name + " must be enabled and exported");
        require(attr(service, "permission").equals(WEAR_BIND_PERMISSION + permission),
                name + " requires binding permission " + WEAR_BIND_PERMISSION + permission);
        require(children(service, "intent-filter").stream().anyMatch(filter ->
                        child(filter, "action", action) != null && child(filter, "data", null) == null),
                name + " requires an intent filter for " + action);
        return service;
    }

    private static void verifyComplicationMetadata(Element complication) {
        require(metadataValue(complication, COMPLICATION + "SUPPORTED_TYPES").equals("SHORT_TEXT"),
                "Wear OS complication requires SUPPORTED_TYPES=SHORT_TEXT");
        String error = "Wear OS complication requires UPDATE_PERIOD_SECONDS of 0 or at least 300";
        int updatePeriod;
        try {
            updatePeriod = Integer.parseInt(metadataValue(complication, COMPLICATION + "UPDATE_PERIOD_SECONDS"));
        } catch (NumberFormatException e) {
            throw new IllegalArgumentException(error);
        }
        require(updatePeriod == 0 || updatePeriod >= 300, error);
    }

    private static String metadataValue(Element service, String name) {
        Element metadata = child(service, "meta-data", name);
        return metadata != null && attr(metadata, "resource").isEmpty() ? attr(metadata, "value") : "";
    }

    private static boolean enabled(Element element) {
        return Set.of("", "true").contains(attr(element, "enabled"));
    }

    private static String attr(Element element, String name) {
        return element.getAttributeNS(ANDROID, name);
    }

    private static Element child(Element parent, String tag, String name) {
        return children(parent, tag).stream()
                .filter(element -> name == null || name.equals(attr(element, "name")))
                .findFirst().orElse(null);
    }

    private static List<Element> children(Element parent, String tag) {
        List<Element> children = new ArrayList<>();
        for (Node node = parent.getFirstChild(); node != null; node = node.getNextSibling()) {
            if (node instanceof Element element && element.getTagName().equals(tag)) {
                children.add(element);
            }
        }
        return children;
    }

    private static void require(boolean condition, String message) {
        if (!condition) {
            throw new IllegalArgumentException(message);
        }
    }
}
