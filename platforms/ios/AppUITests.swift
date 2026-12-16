import XCTest

@MainActor
final class AppUITests: XCTestCase {
    private static let launchTimeout: TimeInterval = 60
    private static let stepTimeout: TimeInterval = 20

    /// A syntactically valid `quant://link` whose address refuses connections.
    /// The certificate is never reached, so accepting it reaches the paired
    /// screen with the vault out of reach; no phone is enrolled.
    private static let syntheticLink = URL(
        string: "quant://link?addr=127.0.0.1:1&fp=" + String(repeating: "0", count: 64)
    )!
    private static let relayLink = URL(
        string: "quant://link?relay=wss%3A%2F%2Frelay.example&rid=abcdefghijklmnopqrstuvwxyz&fp="
            + String(repeating: "0", count: 64)
    )!

    /// A fresh phone cannot collect, browse Vault, or Ask until it pairs, and
    /// opt-in grants stay unrequested. Opening a link only offers review, warm
    /// or cold, and never connects on its own.
    ///
    /// Run on an empty dedicated simulator with the test bundle identity;
    /// XCTest preserves an earlier install's state.
    func testFreshPhoneAndUnreachableVault() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launch()

        XCTAssertTrue(
            app.staticTexts["YOUR PRIVATE MEMORY"].waitForExistence(timeout: Self.launchTimeout),
            "A fresh phone did not open on the unpaired welcome screen"
        )
        waitForLaunchAnimation(app)
        XCTAssertTrue(app.buttons["Connect to my vault"].exists)
        XCTAssertTrue(app.buttons["Explore sample vault"].exists)

        // The paired navigation and every companion capability are absent
        // before pairing: Collect, Vault, and Ask cannot be reached yet.
        XCTAssertFalse(app.buttons["Phone tab"].exists)
        XCTAssertFalse(app.buttons["Vault tab"].exists)
        XCTAssertFalse(app.buttons["Ask tab"].exists)
        XCTAssertFalse(app.switches["Collect on this phone"].exists)
        XCTAssertFalse(app.staticTexts["View stats on this phone"].exists)
        XCTAssertFalse(app.staticTexts["Ask your approved agents"].exists)
        XCTAssertFalse(app.buttons["Allow location"].exists)
        XCTAssertFalse(app.buttons["Allow all the time"].exists)

        // Pairing is manual and asks for nothing else: the link field, a
        // Connect action, and no grant or pairing code before a request.
        app.buttons["Connect to my vault"].tap()
        XCTAssertTrue(
            app.staticTexts["STEP 1 OF 2"].waitForExistence(timeout: Self.stepTimeout),
            "The pairing screen did not open"
        )
        XCTAssertTrue(app.staticTexts["Connect to your vault"].exists)
        XCTAssertTrue(app.textFields["Pairing link"].exists)
        XCTAssertTrue(app.buttons["Connect"].exists)
        XCTAssertFalse(app.staticTexts["STEP 2 OF 2"].exists)
        XCTAssertFalse(app.buttons["Allow location"].exists)
        app.buttons["Connect"].tap()
        XCTAssertTrue(app.staticTexts["Paste the link `quant link` prints first"]
            .waitForExistence(timeout: Self.stepTimeout))
        app.buttons["Back"].tap()
        XCTAssertTrue(
            app.staticTexts["YOUR PRIVATE MEMORY"].waitForExistence(timeout: Self.stepTimeout)
        )
        XCTAssertFalse(app.buttons["Phone tab"].exists)

        // A link opened while the app is running is reviewable only. Nothing
        // is sent, no pairing starts, and no grant is requested.
        app.open(Self.syntheticLink)
        XCTAssertTrue(
            app.staticTexts["Connect to this vault?"].waitForExistence(timeout: Self.stepTimeout),
            "A warm link did not show the review card"
        )
        waitForLaunchAnimation(app)
        XCTAssertTrue(
            app.staticTexts.matching(
                NSPredicate(format: "label CONTAINS %@", "127.0.0.1:1")
            ).firstMatch.exists,
            "The review card did not name the vault the link points to"
        )
        XCTAssertTrue(app.staticTexts["YOUR PRIVATE MEMORY"].exists)
        XCTAssertFalse(app.staticTexts["STEP 1 OF 2"].exists)
        XCTAssertFalse(app.staticTexts["STEP 2 OF 2"].exists)
        XCTAssertFalse(
            app.buttons["Phone tab"].waitForExistence(timeout: 2),
            "Opening a link started pairing without tapping Connect"
        )
        XCTAssertFalse(app.buttons["Allow location"].exists)
        app.buttons["Not now"].tap()
        XCTAssertFalse(app.staticTexts["Connect to this vault?"].exists)
        XCTAssertTrue(app.staticTexts["YOUR PRIVATE MEMORY"].exists)
        XCTAssertFalse(app.buttons["Phone tab"].exists)

        app.open(Self.relayLink)
        XCTAssertTrue(app.staticTexts["Connect to this vault?"].waitForExistence(timeout: Self.stepTimeout))
        XCTAssertTrue(app.staticTexts.matching(
            NSPredicate(format: "label CONTAINS %@", "through the relay at relay.example")
        ).firstMatch.exists)
        app.buttons["Not now"].tap()

        // The app retains the unreachable link without enrolling this phone.
        app.open(Self.syntheticLink)
        XCTAssertTrue(
            app.staticTexts["Connect to this vault?"].waitForExistence(timeout: Self.stepTimeout)
        )
        waitForLaunchAnimation(app)
        app.buttons["Connect to the vault in the link"].tap()
        XCTAssertTrue(
            app.buttons["Phone tab"].waitForExistence(timeout: 60),
            "The phone did not reach the out-of-reach screen"
        )
        XCTAssertTrue(app.staticTexts["Your vault is out of reach"].exists)
        XCTAssertTrue(app.switches["Collect on this phone"].exists)
        XCTAssertFalse(app.buttons["Explore sample vault"].exists)
        XCTAssertFalse(app.staticTexts["SAMPLE DATA"].exists)

        // Vault and Ask are opt-in. Before a grant each shows its access
        // request, not data, and neither asks for collection permissions.
        app.buttons["Vault tab"].tap()
        XCTAssertTrue(
            app.staticTexts["View stats on this phone"].waitForExistence(timeout: Self.stepTimeout)
        )
        XCTAssertTrue(app.buttons["Request access"].exists)
        XCTAssertTrue(app.switches["Select stats access"].exists)
        XCTAssertFalse(app.buttons["24 hours"].exists)
        XCTAssertFalse(app.buttons["Allow location"].exists)

        app.buttons["Ask tab"].tap()
        XCTAssertTrue(
            app.staticTexts["Ask your approved agents"].waitForExistence(timeout: Self.stepTimeout)
        )
        XCTAssertTrue(app.buttons["Request access"].exists)
        XCTAssertTrue(app.switches["Select Ask agents"].exists)
        XCTAssertFalse(app.textFields["Question for selected agent"].exists)
        XCTAssertFalse(app.buttons["Allow location"].exists)

        // Returning to Collect leaves collection and its controls in place.
        app.buttons["Phone tab"].tap()
        XCTAssertTrue(
            app.switches["Collect on this phone"].waitForExistence(timeout: Self.stepTimeout)
        )
        XCTAssertTrue(app.staticTexts["What this phone records"].exists)

        // A cold launch by link, while a link is saved, still only reviews the
        // link: it never replaces the vault or connects by itself.
        app.terminate()
        app.open(Self.syntheticLink)
        XCTAssertTrue(
            app.staticTexts["Connect to another vault?"]
                .waitForExistence(timeout: Self.launchTimeout),
            "A cold link did not show the replacement review card"
        )
        waitForLaunchAnimation(app)
        XCTAssertTrue(
            app.staticTexts.matching(
                NSPredicate(format: "label CONTAINS %@", "This phone is already connected")
            ).firstMatch.exists,
            "The replacement review card did not explain what connecting would change"
        )
        XCTAssertTrue(app.staticTexts["Your vault is out of reach"].exists)
        XCTAssertFalse(app.staticTexts["STEP 2 OF 2"].exists)
        app.buttons["Not now"].tap()
        XCTAssertTrue(app.staticTexts["Your vault is out of reach"].exists)
        app.buttons["Use another link"].tap()
        XCTAssertTrue(app.staticTexts["YOUR PRIVATE MEMORY"]
            .waitForExistence(timeout: Self.stepTimeout))
    }

    /// Any unpaired phone can enter the clearly labelled, read-only Sample
    /// vault from Welcome, inspect fictional Vault stats and Sample Ask, and
    /// return cleanly to the actual unpaired state without pairing, grants, or
    /// network activity.
    func testSampleVaultFromWelcomeAndExit() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launch()

        XCTAssertTrue(
            app.staticTexts["YOUR PRIVATE MEMORY"].waitForExistence(timeout: Self.launchTimeout),
            "An unpaired phone did not open on the welcome screen"
        )
        waitForLaunchAnimation(app)
        XCTAssertTrue(app.buttons["Explore sample vault"].exists)
        app.buttons["Explore sample vault"].tap()

        XCTAssertTrue(
            app.staticTexts["SAMPLE DATA"].waitForExistence(timeout: Self.stepTimeout),
            "Sample vault did not show its fictional data badge"
        )
        XCTAssertTrue(app.staticTexts["SAMPLE VAULT · READ-ONLY"].exists)
        XCTAssertTrue(app.buttons["Exit sample vault"].exists)
        XCTAssertTrue(app.buttons["Sample Vault tab"].exists)
        XCTAssertTrue(app.buttons["Sample Ask tab"].exists)

        // Paired tabs, collection, permission, and live companion controls
        // remain absent in Sample vault.
        XCTAssertFalse(app.buttons["Phone tab"].exists)
        XCTAssertFalse(app.buttons["Vault tab"].exists)
        XCTAssertFalse(app.buttons["Ask tab"].exists)
        XCTAssertFalse(app.switches["Collect on this phone"].exists)
        XCTAssertFalse(app.buttons["Allow location"].exists)
        XCTAssertFalse(app.buttons["Manage access"].exists)
        XCTAssertFalse(app.buttons["Refresh"].exists)

        // Populated fictional Vault supports range switching and stream detail
        // completely offline.
        XCTAssertTrue(app.staticTexts["Heart rate"].waitForExistence(timeout: Self.stepTimeout))
        XCTAssertTrue(app.staticTexts["Range: Sample day 08:00 – Sample day 20:00"].exists)
        app.buttons["Show past 7 days"].tap()
        XCTAssertTrue(
            app.staticTexts["Range: Sample Mon 08:00 – Sample Sun 20:00"]
                .waitForExistence(timeout: Self.stepTimeout)
        )
        app.buttons["Open Heart rate detail"].tap()
        XCTAssertTrue(
            app.staticTexts["Mean 66 bpm · Min 52 bpm · Max 124 bpm"]
                .waitForExistence(timeout: Self.stepTimeout)
        )
        app.buttons["All streams"].tap()
        XCTAssertTrue(app.staticTexts["Focus"].waitForExistence(timeout: Self.stepTimeout))

        // Sample Ask shows prewritten fictional replies with no live composer.
        app.buttons["Sample Ask tab"].tap()
        XCTAssertTrue(app.staticTexts["Sample Ask"].waitForExistence(timeout: Self.stepTimeout))
        XCTAssertTrue(app.staticTexts["Read-only sample"].exists)
        XCTAssertTrue(app.staticTexts["Sample Health Coach"].exists)
        XCTAssertTrue(
            app.staticTexts.matching(
                NSPredicate(format: "label == %@", "SAMPLE REPLY")
            ).firstMatch.exists
        )
        XCTAssertFalse(app.textFields["Question for selected agent"].exists)
        XCTAssertFalse(app.buttons["Send question"].exists)

        // Exiting Sample vault returns directly to the actual unpaired Welcome
        // screen.
        app.buttons["Exit sample vault"].tap()
        XCTAssertTrue(
            app.staticTexts["YOUR PRIVATE MEMORY"].waitForExistence(timeout: Self.stepTimeout),
            "Exiting Sample vault did not return to Welcome"
        )
        XCTAssertTrue(app.buttons["Connect to my vault"].exists)
        XCTAssertFalse(app.staticTexts["SAMPLE DATA"].exists)
        XCTAssertFalse(app.buttons["Sample Vault tab"].exists)
        XCTAssertFalse(app.buttons["Phone tab"].exists)

        // Re-entering resets cleanly, and a warm inbound quant://link exits
        // Sample vault to show the real review card without connecting.
        app.buttons["Explore sample vault"].tap()
        XCTAssertTrue(
            app.staticTexts["Range: Sample day 08:00 – Sample day 20:00"]
                .waitForExistence(timeout: Self.stepTimeout)
        )
        app.open(Self.syntheticLink)
        XCTAssertTrue(
            app.staticTexts["Connect to this vault?"].waitForExistence(timeout: Self.stepTimeout),
            "An inbound link while in Sample vault did not show the review card"
        )
        waitForLaunchAnimation(app)
        XCTAssertFalse(app.staticTexts["SAMPLE DATA"].exists)
        XCTAssertTrue(app.staticTexts["YOUR PRIVATE MEMORY"].exists)
        app.buttons["Not now"].tap()
        XCTAssertFalse(app.staticTexts["Connect to this vault?"].exists)
        XCTAssertTrue(app.staticTexts["YOUR PRIVATE MEMORY"].exists)
    }

    /// The launch animation covers the screen for a moment. Its wordmark is
    /// reachable before the screen beneath it, so wait until it has cleared
    /// before tapping a control it would otherwise receive.
    private func waitForLaunchAnimation(_ app: XCUIApplication) {
        let splash = app.staticTexts["Your life, measured. Yours alone."]
        if splash.exists {
            XCTAssertTrue(
                splash.waitForNonExistence(timeout: 10),
                "The launch animation did not clear"
            )
        }
    }
}
