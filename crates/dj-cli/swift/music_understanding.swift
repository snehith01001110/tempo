// The bridge to Apple's Music Understanding framework (macOS 27 and later), ST-06.
//
// A C interface, called from `crates/dj-cli/src/ffi/music_understanding.rs`:
//
//   int   dj_mu_available(void);                         // 1 on macOS 27 and later
//   char *dj_mu_instrument_activity(const char *path);  // JSON; free with dj_mu_free
//   void  dj_mu_free(char *json);
//
// The JSON is one of
//   {"absent": "<why>"}                       the framework is not on this Mac
//   {"error": "<what failed>"}                the framework refused the file
//   {"os_build": "...", "activity": {"vocal": [[t, v], ...], ...},
//    "ranges": {"vocal": [[start, end], ...], ...}}
// with times in seconds and values from 0 (absent) to 1 (fully active), as the framework
// reports them. The framework is weakly linked: on an older macOS the call answers "absent".

import AVFoundation
import Foundation
import MusicUnderstanding

/// Holds the answer between the analysis task and the waiting caller.
private final class Answer: @unchecked Sendable {
    var json = "{\"error\":\"no answer\"}"
}

@_cdecl("dj_mu_instrument_activity")
public func dj_mu_instrument_activity(_ path: UnsafePointer<CChar>) -> UnsafeMutablePointer<CChar>? {
    let file = String(cString: path)
    guard #available(macOS 27.0, *) else {
        return strdup("{\"absent\":\"macOS 27 or later is needed\"}")
    }
    let answer = Answer()
    let done = DispatchSemaphore(value: 0)
    Task.detached {
        answer.json = await analyze(file)
        done.signal()
    }
    done.wait()
    return strdup(answer.json)
}

@_cdecl("dj_mu_available")
public func dj_mu_available() -> Int32 {
    if #available(macOS 27.0, *) {
        return 1
    }
    return 0
}

@_cdecl("dj_mu_free")
public func dj_mu_free(_ json: UnsafeMutablePointer<CChar>?) {
    free(json)
}

@available(macOS 27.0, *)
private func analyze(_ file: String) async -> String {
    do {
        let asset = AVURLAsset(url: URL(fileURLWithPath: file))
        let session = try await MusicUnderstandingSession(asset: asset)
        let result = try await session.analyze(for: [.instrumentActivity])
        guard let activity = result.instrumentActivity else {
            return "{\"error\":\"no instrument activity in the result\"}"
        }
        var out = "{\"os_build\":" + quoted(osBuild()) + ",\"activity\":{"
        out += activity.activity
            .sorted { $0.key.rawValue < $1.key.rawValue }
            .map { inst, values in
                quoted(inst.rawValue) + ":["
                    + values.map { "[\(seconds($0.time)),\(Double($0.value))]" }
                        .joined(separator: ",") + "]"
            }
            .joined(separator: ",")
        out += "},\"ranges\":{"
        out += activity.ranges
            .sorted { $0.key.rawValue < $1.key.rawValue }
            .map { inst, ranges in
                quoted(inst.rawValue) + ":["
                    + ranges.map { "[\(seconds($0.start)),\(seconds($0.end))]" }
                        .joined(separator: ",") + "]"
            }
            .joined(separator: ",")
        out += "}}"
        return out
    } catch {
        return "{\"error\":" + quoted(String(describing: error)) + "}"
    }
}

private func seconds(_ t: CMTime) -> Double {
    let s = t.seconds
    return s.isFinite ? s : 0
}

private func osBuild() -> String {
    var size = 0
    sysctlbyname("kern.osversion", nil, &size, nil, 0)
    var buf = [CChar](repeating: 0, count: max(size, 1))
    sysctlbyname("kern.osversion", &buf, &size, nil, 0)
    return String(cString: buf)
}

private func quoted(_ s: String) -> String {
    var out = "\""
    for c in s.unicodeScalars {
        switch c {
        case "\"": out += "\\\""
        case "\\": out += "\\\\"
        case _ where c.value < 0x20: out += String(format: "\\u%04x", c.value)
        default: out.unicodeScalars.append(c)
        }
    }
    return out + "\""
}
