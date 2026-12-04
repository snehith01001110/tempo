// The product licence in the app (RL-08, ADR 0040): where it stands, shown in About, and a
// licence file added from the menu. The engine verifies the file (`dj-licence`) and stores it
// only if it verifies; the shell only carries the text and shows the answer.
//
// Only a build with the licence check (`scripts/app --licence-check`, `DJLicenceCheck` = on in
// Info.plist) shows any of this. Every build is without it by default: no menu item, nothing
// in About, nothing asked of the engine.

import AppKit
import UniformTypeIdentifiers

/// What the engine said about the licence, in words.
struct LicenceSummary: Sendable {
    /// Whether the engine checks a licence at all.
    let checked: Bool
    /// `licensed`, `trial`, `ended` or `off`.
    let state: String
    /// Where it stands, in a sentence.
    let line: String
    /// Why the stored file, if any, was not accepted.
    let problem: String?

    init(json: [String: Any]) {
        checked = json["checked"] as? Bool ?? false
        state = json["state"] as? String ?? "off"
        problem = json["problem"] as? String
        switch state {
        case "licensed":
            let who = json["licensee"] as? String ?? "—"
            let major = (json["major"] as? Int).map(String.init) ?? "—"
            let until = (json["expires"] as? String).map { ", valid until \($0)" } ?? ""
            line = "Licensed to \(who) (version \(major)\(until))."
        case "trial":
            if let days = json["trial_days_left"] as? Int {
                line = "Trial: \(days) \(days == 1 ? "day" : "days") left."
            } else {
                line = "Trial."
            }
        case "ended":
            line = "The trial has ended: the set playing finishes, and a new set starts once a licence file is added. Nothing is deleted."
        default:
            line = ""
        }
    }
}

/// The longest file sent as a licence (the engine's limit; a real one is under 1 KB).
private let maxLicenceBytes = 16 * 1024

@MainActor
final class Licence {
    /// Whether this build checks a licence (`scripts/app --licence-check`).
    static var checked: Bool {
        (Bundle.main.object(forInfoDictionaryKey: "DJLicenceCheck") as? String) == "on"
    }

    /// The last answer from the engine, for About.
    private(set) var summary: LicenceSummary?

    /// Asks the engine where the licence stands.
    func refresh(_ endpoint: EngineEndpoint, done: @escaping @MainActor (LicenceSummary?) -> Void) {
        var request = URLRequest(url: endpoint.origin.appendingPathComponent("v1/licence"))
        request.setValue("Bearer \(endpoint.token)", forHTTPHeaderField: "Authorization")
        URLSession.shared.dataTask(with: request) { @Sendable [weak self] data, _, _ in
            let json = data.flatMap { try? JSONSerialization.jsonObject(with: $0) as? [String: Any] }
            let summary = json.map(LicenceSummary.init(json:))
            onMain {
                if let summary { self?.summary = summary }
                done(summary)
            }
        }.resume()
    }

    /// Sends the file at `url` to the engine. `done` gets whether it was accepted and what the
    /// engine said.
    func add(
        _ url: URL, to endpoint: EngineEndpoint,
        done: @escaping @MainActor (_ accepted: Bool, _ message: String) -> Void
    ) {
        let text: String
        do {
            let data = try Data(contentsOf: url)
            guard data.count <= maxLicenceBytes else {
                done(false, "This file is too long to be a licence file.")
                return
            }
            text = String(decoding: data, as: UTF8.self)
        } catch {
            done(false, "The file could not be read: \(error.localizedDescription)")
            return
        }
        var request = URLRequest(url: endpoint.origin.appendingPathComponent("v1/licence"))
        request.httpMethod = "POST"
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        request.setValue("Bearer \(endpoint.token)", forHTTPHeaderField: "Authorization")
        request.httpBody = try? JSONSerialization.data(withJSONObject: ["text": text])
        URLSession.shared.dataTask(with: request) { @Sendable [weak self] data, _, error in
            let json = data.flatMap { try? JSONSerialization.jsonObject(with: $0) as? [String: Any] }
            let accepted = json?["accepted"] as? Bool ?? false
            let message =
                json?["message"] as? String
                ?? "The engine did not answer\(error.map { ": \($0.localizedDescription)" } ?? ".")"
            let summary = (json?["licence"] as? [String: Any]).map(LicenceSummary.init(json:))
            onMain {
                if let summary { self?.summary = summary }
                done(accepted, message)
            }
        }.resume()
    }

    /// The file panel for a licence file.
    static func panel() -> NSOpenPanel {
        let panel = NSOpenPanel()
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = false
        panel.allowedContentTypes = [.plainText, .text, .data]
        panel.message = "Choose the licence file you received for \(App.name)"
        panel.prompt = "Add"
        return panel
    }
}
