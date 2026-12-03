// Updates (RL-07, ADR 0040). Until the updater is built and configured, Check for Updates is
// shown and disabled.

import AppKit

@MainActor
final class Updates {
    /// Whether checking is possible: never in this build.
    var enabled: Bool { false }

    /// Starts the updater, when there is one.
    func start() {}

    /// Checks now, when enabled.
    func check() {}
}
