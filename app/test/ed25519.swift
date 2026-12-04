// A throwaway Ed25519 key for the update check (RL-07, `scripts/update-check`), and signatures
// made with it, the kind Sparkle verifies (`sparkle:edSignature`). Never for a real key: the
// owner makes those offline with Sparkle's own tools (docs/release/updates.md).
//
//   ed25519 keygen DIR        writes DIR/private.key (base64), prints the public key (base64)
//   ed25519 sign KEY FILE     prints FILE's signature (base64)

import CryptoKit
import Foundation

func fail(_ message: String) -> Never {
    FileHandle.standardError.write(Data("ed25519: \(message)\n".utf8))
    exit(1)
}

let args = CommandLine.arguments
switch (args.count, args.count > 1 ? args[1] : "") {
case (3, "keygen"):
    let key = Curve25519.Signing.PrivateKey()
    let dir = URL(fileURLWithPath: args[2], isDirectory: true)
    do {
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let file = dir.appendingPathComponent("private.key")
        try Data(key.rawRepresentation.base64EncodedString().utf8).write(to: file)
        try FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: file.path)
    } catch {
        fail("could not write the key: \(error)")
    }
    print(key.publicKey.rawRepresentation.base64EncodedString())
case (4, "sign"):
    guard let text = try? String(contentsOfFile: args[2], encoding: .utf8),
        let raw = Data(base64Encoded: text.trimmingCharacters(in: .whitespacesAndNewlines)),
        let key = try? Curve25519.Signing.PrivateKey(rawRepresentation: raw)
    else { fail("could not read the key \(args[2])") }
    guard let data = FileManager.default.contents(atPath: args[3]) else { fail("could not read \(args[3])") }
    guard let signature = try? key.signature(for: data) else { fail("could not sign") }
    print(signature.base64EncodedString())
default:
    fail("usage: ed25519 keygen DIR | ed25519 sign KEY FILE")
}
