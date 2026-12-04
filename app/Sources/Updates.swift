// Updates (RL-07, ADR 0040): Sparkle 2, built in and off by default.
//
// The feed's address and its EdDSA public key are read from the bundle's Info.plist
// (`SUFeedURL`, `SUPublicEDKey`), which `scripts/app` leaves empty unless DJ_UPDATE_FEED_URL and
// DJ_UPDATE_PUBLIC_KEY are set. Empty means no updater is started, nothing is ever fetched, and
// Check for Updates stays disabled. Automatic checks are off (`SUEnableAutomaticChecks`), so
// even a configured build checks only when asked.

import AppKit

#if canImport(Sparkle)
    import Sparkle
#endif

/// The app's own update check (`scripts/update-check`): check at once, download what is found
/// without asking, quit so that it installs, and do not relaunch (the relaunched app would not
/// have the check's environment, and so not its state directory).
private let testUpdate = ProcessInfo.processInfo.environment["DJ_APP_TEST_UPDATE"] == "1"

@MainActor
final class Updates: NSObject {
    /// The feed and key, when this build has both. Never in the personal build (ADR 0024): it
    /// is never distributed, so nothing may update it from a feed.
    static var configured: Bool {
        if App.personal { return false }
        let info = Bundle.main.infoDictionary ?? [:]
        let feed = (info["SUFeedURL"] as? String) ?? ""
        let key = (info["SUPublicEDKey"] as? String) ?? ""
        return !feed.isEmpty && !key.isEmpty
    }

    #if canImport(Sparkle)
        private var controller: SPUStandardUpdaterController?
    #endif

    /// Whether Check for Updates can run now.
    var enabled: Bool {
        #if canImport(Sparkle)
            return controller?.updater.canCheckForUpdates ?? false
        #else
            return false
        #endif
    }

    /// Starts the updater when this build is configured for updates; otherwise does nothing.
    func start() {
        #if canImport(Sparkle)
            guard Updates.configured else { return }
            let controller = SPUStandardUpdaterController(
                startingUpdater: false, updaterDelegate: self, userDriverDelegate: nil)
            do {
                try controller.updater.start()
            } catch {
                FileHandle.standardError.write(Data("updates: not started: \(error)\n".utf8))
                return
            }
            self.controller = controller
            if testUpdate {
                // Sparkle downloads by itself only where it also checks by itself.
                controller.updater.automaticallyChecksForUpdates = true
                controller.updater.automaticallyDownloadsUpdates = true
                controller.updater.checkForUpdatesInBackground()
            }
        #endif
    }

    /// Check for Updates…
    func check() {
        #if canImport(Sparkle)
            controller?.checkForUpdates(nil)
        #endif
    }
}

#if canImport(Sparkle)
    extension Updates: SPUUpdaterDelegate {
        nonisolated func updater(
            _ updater: SPUUpdater, willInstallUpdateOnQuit item: SUAppcastItem,
            immediateInstallationBlock: @escaping () -> Void
        ) -> Bool {
            // Sparkle's own way: the installer waits and installs when the app quits. The update
            // check quits at once, as a person quitting would.
            if testUpdate {
                note("installing \(item.versionString) on quit")
                onMain { later(1) { NSApp.terminate(nil) } }
            }
            return false
        }

        nonisolated func updaterShouldRelaunchApplication(_ updater: SPUUpdater) -> Bool {
            !testUpdate
        }

        nonisolated func updater(_ updater: SPUUpdater, didAbortWithError error: any Error) {
            note("aborted: \(error)")
        }

        nonisolated func updater(_ updater: SPUUpdater, didFindValidUpdate item: SUAppcastItem) {
            note("found \(item.versionString)")
        }

        nonisolated func updater(
            _ updater: SPUUpdater, failedToDownloadUpdate item: SUAppcastItem, error: any Error
        ) {
            note("download failed: \(error)")
        }

        nonisolated func updater(
            _ updater: SPUUpdater, didFinishUpdateCycleFor updateCheck: SPUUpdateCheck,
            error: (any Error)?
        ) {
            note("cycle finished: \(error.map { "\($0)" } ?? "no error")")
        }
    }

    /// What the updater did, on standard error, for the update check only.
    private func note(_ text: String) {
        if testUpdate {
            FileHandle.standardError.write(Data("updates: \(text)\n".utf8))
        }
    }
#endif
