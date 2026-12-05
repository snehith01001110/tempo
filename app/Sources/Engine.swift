// The engine inside the bundle (RL-06, ADR 0040): `dj serve` started as a child in a process
// group of its own, on a free port, with its own API token.
//
// The token never leaves this process and the engine: the engine makes it and prints it on a
// pipe only this process reads; it is in no argument, environment variable, file or URL. The
// engine's standard input is a pipe this process holds open, so when the app goes away (even
// killed) the engine and its analysis workers stop too (`--quit-when-stdin-closes`).

import AppKit
import Darwin

/// What the engine said when it was ready.
struct EngineEndpoint: Sendable {
    /// `http://127.0.0.1:PORT`
    let origin: URL
    let port: Int
    let token: String
}

@MainActor
final class Engine {
    enum State {
        case idle
        case starting
        case ready(EngineEndpoint)
        case stopping
    }

    private(set) var state: State = .idle
    /// Called once the engine answers.
    var onReady: ((EngineEndpoint) -> Void)?
    /// Called when the engine stops without being asked: its exit description and last lines.
    var onDied: ((String, [String]) -> Void)?

    private var pid: pid_t = 0
    private var stdinWrite: Int32 = -1
    private var output: FileHandle?
    private var exitSource: DispatchSourceProcess?
    private var pending = Data()
    private var lastLines: [String] = []
    private var log: FileHandle?
    private var address: (URL, Int)?
    private var token: String?
    private var stopWaiters: [() -> Void] = []
    /// The engine's exit status, once reaped and until its exit is handled.
    private var exitStatus: Int32?
    /// The engine's output has ended.
    private var outputClosed = false
    /// Whether this start already retried on another port.
    private var retriedPort = false

    /// Starts the engine. `resume` continues the saved set (after a crash).
    func start(resume: Bool = false) {
        guard case .idle = state else { return }
        state = .starting
        outputClosed = false
        exitStatus = nil
        pending = Data()
        lastLines = []
        address = nil
        token = nil
        guard let exe = Bundle.main.url(forAuxiliaryExecutable: "dj-engine"),
            let resources = Bundle.main.resourceURL
        else {
            fail("The engine is missing from the app.")
            return
        }
        let port = retriedPort ? (Engine.bindable(0) ?? 0) : Engine.choosePort()
        var args = [
            exe.path, "serve",
            "--listen", "127.0.0.1:\(port)",
            "--ui", resources.appendingPathComponent("ui").path,
            "--models", resources.appendingPathComponent("models").path,
            "--quit-when-stdin-closes",
        ]
        // The bundle's own settings, when it has them: the personal build's turn research-only
        // models on (ADR 0024). The sellable build has none and runs on the defaults.
        let config = resources.appendingPathComponent("config.toml")
        if FileManager.default.fileExists(atPath: config.path) {
            args += ["--config", config.path]
        }
        if resume { args.append("--resume") }
        // A silent device instead of the sound card: development and the app's own checks.
        if ProcessInfo.processInfo.environment["DJ_APP_MOCK"] == "1" { args.append("--mock") }
        var env = ProcessInfo.processInfo.environment
        // The engine makes its own token; one from the environment would be visible to others.
        env.removeValue(forKey: "DJ_API_TOKEN")
        // The state folder: `DJ_HOME` when set, else the bundle's own (the personal build keeps
        // its library, sets and ratings apart from the sellable one's).
        env["DJ_HOME"] = Engine.stateHome().path
        openLog()
        do {
            try spawn(args: args, env: env)
        } catch {
            fail("The engine did not start: \(error)")
        }
    }

    /// Stops the engine: its standard input closes, it saves the set and ends its workers.
    /// What is still running after a few seconds is ended by force. `done` runs once it is gone.
    func stop(_ done: @escaping () -> Void) {
        switch state {
        case .idle:
            done()
            return
        case .stopping:
            stopWaiters.append(done)
            return
        case .starting, .ready:
            break
        }
        state = .stopping
        stopWaiters.append(done)
        closeStdin()
        let pid = self.pid
        later(6) { [weak self] in
            guard let self, self.pid == pid, pid > 0 else { return }
            Engine.signalGroup(pid, SIGCONT)
            Engine.signalGroup(pid, SIGTERM)
            later(3) { [weak self] in
                guard let self, self.pid == pid, pid > 0 else { return }
                Engine.signalGroup(pid, SIGKILL)
            }
        }
    }

    // MARK: - Starting

    private func spawn(args: [String], env: [String: String]) throws {
        var input: [Int32] = [-1, -1]
        var out: [Int32] = [-1, -1]
        guard pipe(&input) == 0, pipe(&out) == 0 else { throw POSIXError(.EMFILE) }
        var actions: posix_spawn_file_actions_t?
        posix_spawn_file_actions_init(&actions)
        defer { posix_spawn_file_actions_destroy(&actions) }
        posix_spawn_file_actions_adddup2(&actions, input[0], 0)
        posix_spawn_file_actions_adddup2(&actions, out[1], 1)
        posix_spawn_file_actions_adddup2(&actions, out[1], 2)
        var attr: posix_spawnattr_t?
        posix_spawnattr_init(&attr)
        defer { posix_spawnattr_destroy(&attr) }
        // A group of its own (so it can be ended by force with anything it starts; its analysis
        // workers have groups of their own and leave when it goes, ADR 0055), and no descriptor
        // of this process but the three above.
        // SIGTERM and SIGINT back to their defaults: this process ignores both (it takes them
        // through dispatch sources), and an ignored signal is inherited, so the engine and its
        // analysis workers would ignore the SIGTERM that ends them (found when workers slower
        // than the check's 20 s, the personal build's beat model, outlived a killed app).
        var defaults = sigset_t()
        sigemptyset(&defaults)
        sigaddset(&defaults, SIGTERM)
        sigaddset(&defaults, SIGINT)
        posix_spawnattr_setsigdefault(&attr, &defaults)
        posix_spawnattr_setflags(
            &attr, Int16(POSIX_SPAWN_SETPGROUP | POSIX_SPAWN_CLOEXEC_DEFAULT | POSIX_SPAWN_SETSIGDEF))
        posix_spawnattr_setpgroup(&attr, 0)
        let argv = args.map { strdup($0) } + [nil]
        let envp = env.map { strdup("\($0.key)=\($0.value)") } + [nil]
        defer {
            argv.forEach { free($0) }
            envp.forEach { free($0) }
        }
        var child: pid_t = 0
        let rc = posix_spawn(&child, args[0], &actions, &attr, argv, envp)
        close(input[0])
        close(out[1])
        guard rc == 0 else {
            close(input[1])
            close(out[0])
            throw POSIXError(POSIXErrorCode(rawValue: rc) ?? .EIO)
        }
        _ = fcntl(input[1], F_SETFD, FD_CLOEXEC)
        _ = fcntl(out[0], F_SETFD, FD_CLOEXEC)
        pid = child
        stdinWrite = input[1]
        let handle = FileHandle(fileDescriptor: out[0], closeOnDealloc: true)
        output = handle
        handle.readabilityHandler = { [weak self] h in
            let data = h.availableData
            onMain { self?.received(data) }
        }
        let source = DispatchSource.makeProcessSource(identifier: child, eventMask: .exit, queue: .global())
        // Not isolated to the main actor: it runs on a global queue (Swift checks, and traps).
        source.setEventHandler { @Sendable [weak self] in
            onMain { self?.exited() }
        }
        exitSource = source
        source.resume()
    }

    private func received(_ data: Data) {
        if data.isEmpty {
            output?.readabilityHandler = nil
            output = nil
            outputClosed = true
            finishIfDone()
            return
        }
        pending.append(data)
        while let nl = pending.firstIndex(of: 0x0A) {
            let line = String(decoding: pending[pending.startIndex..<nl], as: UTF8.self)
            pending.removeSubrange(pending.startIndex...nl)
            handle(line: line)
        }
    }

    private func handle(line: String) {
        if line.hasPrefix("API token: ") {
            let t = String(line.dropFirst("API token: ".count))
            if t.count == 64, t.allSatisfy(\.isHexDigit) { token = t }
            // Never logged, never kept anywhere else.
        } else if line.hasPrefix("API on http://"), line.hasSuffix("/v1/") {
            let hostPort = line.dropFirst("API on http://".count).dropLast("/v1/".count)
            if let url = URL(string: "http://\(hostPort)"), let port = url.port {
                address = (url, port)
            }
        }
        if !line.contains("token") {
            keep(line)
        }
        if case .starting = state, let (origin, port) = address, let token {
            let endpoint = EngineEndpoint(origin: origin, port: port, token: token)
            state = .ready(endpoint)
            retriedPort = false
            UserDefaults.standard.set(port, forKey: Engine.portKey)
            onReady?(endpoint)
        }
    }

    /// Adds a line of the shell's own to the engine's log (what the app's check reads).
    func note(_ line: String) {
        keep("app: \(line)")
    }

    private func keep(_ line: String) {
        lastLines.append(line)
        if lastLines.count > 30 { lastLines.removeFirst(lastLines.count - 30) }
        log?.write(Data((line + "\n").utf8))
    }

    private func exited() {
        guard pid > 0 else { return }
        // The group's leader is not yet reaped, so its group id is still this engine's:
        // anything left in it (a worker) is ended before the id can be reused.
        Engine.signalGroup(pid, SIGKILL)
        var status: Int32 = 0
        waitpid(pid, &status, 0)
        pid = 0
        exitSource?.cancel()
        exitSource = nil
        closeStdin()
        exitStatus = status
        // Its last lines may still be on their way: finish once the output has ended too (it
        // ends when the last process of the group is gone), or after a moment at most.
        later(3) { [weak self] in
            guard let self, self.exitStatus != nil else { return }
            self.output?.readabilityHandler = nil
            self.output = nil
            self.outputClosed = true
            self.finishIfDone()
        }
        finishIfDone()
    }

    /// The rest of an exit, once the process is reaped and its output has ended.
    private func finishIfDone() {
        guard let status = exitStatus, outputClosed else { return }
        exitStatus = nil
        outputClosed = false
        let wasStopping: Bool
        if case .stopping = state { wasStopping = true } else { wasStopping = false }
        let wasStarting: Bool
        if case .starting = state { wasStarting = true } else { wasStarting = false }
        state = .idle
        try? log?.close()
        log = nil
        if wasStopping {
            let waiters = stopWaiters
            stopWaiters = []
            waiters.forEach { $0() }
            return
        }
        // A port taken between choosing and binding: try once more on another.
        if wasStarting, !retriedPort, lastLines.contains(where: { $0.contains("listening on") }) {
            retriedPort = true
            start()
            return
        }
        retriedPort = false
        onDied?(Engine.describe(status), lastLines)
    }

    private func fail(_ message: String) {
        state = .idle
        onDied?(message, lastLines)
    }

    private func closeStdin() {
        if stdinWrite >= 0 {
            close(stdinWrite)
            stdinWrite = -1
        }
    }

    // MARK: - Helpers

    private static let portKey = "enginePort"

    /// The port used last, if it is still free (the console's settings are kept per address),
    /// else any free port.
    private static func choosePort() -> Int {
        let last = UserDefaults.standard.integer(forKey: portKey)
        if last > 0, bindable(last) != nil { return last }
        return bindable(0) ?? 0
    }

    /// Binds 127.0.0.1:`port` for a moment; returns the port bound, or nil.
    private static func bindable(_ port: Int) -> Int? {
        let fd = socket(AF_INET, SOCK_STREAM, 0)
        guard fd >= 0 else { return nil }
        defer { close(fd) }
        var addr = sockaddr_in()
        addr.sin_len = UInt8(MemoryLayout<sockaddr_in>.size)
        addr.sin_family = sa_family_t(AF_INET)
        addr.sin_port = in_port_t(UInt16(port).bigEndian)
        addr.sin_addr = in_addr(s_addr: inet_addr("127.0.0.1"))
        var len = socklen_t(MemoryLayout<sockaddr_in>.size)
        let ok = withUnsafeMutablePointer(to: &addr) { p in
            p.withMemoryRebound(to: sockaddr.self, capacity: 1) { sa in
                bind(fd, sa, len) == 0 && getsockname(fd, sa, &len) == 0
            }
        }
        return ok ? Int(UInt16(bigEndian: addr.sin_port)) : nil
    }

    private static func signalGroup(_ pid: pid_t, _ signal: Int32) {
        if pid > 0 { killpg(pid, signal) }
    }

    private static func describe(_ status: Int32) -> String {
        let signal = status & 0x7f
        if signal == 0 { return "It exited with code \((status >> 8) & 0xff)." }
        return "It was stopped by signal \(signal)."
    }

    /// Where the engine keeps its state: `$DJ_HOME`, else `~/Library/Application Support/`
    /// and the bundle's `DJStateFolder` (`scripts/app` writes it: `dj` for the sellable build,
    /// where `crates/dj-cli/src/paths.rs` puts it too; `dj Personal` for the personal build).
    static func stateHome() -> URL {
        let env = ProcessInfo.processInfo.environment
        if let h = env["DJ_HOME"], !h.isEmpty {
            return URL(fileURLWithPath: h, isDirectory: true)
        }
        let folder = (Bundle.main.object(forInfoDictionaryKey: "DJStateFolder") as? String)
            .flatMap { $0.isEmpty ? nil : $0 } ?? "dj"
        let user: URL
        if let h = env["HOME"], !h.isEmpty {
            user = URL(fileURLWithPath: h, isDirectory: true)
        } else {
            user = FileManager.default.homeDirectoryForCurrentUser
        }
        return user.appendingPathComponent("Library/Application Support", isDirectory: true)
            .appendingPathComponent(folder, isDirectory: true)
    }

    /// The engine's own log beside its state ([`stateHome`]). Lines that name the token are
    /// left out.
    private func openLog() {
        let home = Engine.stateHome()
        try? FileManager.default.createDirectory(at: home, withIntermediateDirectories: true)
        let file = home.appendingPathComponent("app-engine.log")
        FileManager.default.createFile(atPath: file.path, contents: nil)
        log = try? FileHandle(forWritingTo: file)
    }
}
