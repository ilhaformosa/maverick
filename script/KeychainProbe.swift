// The store is only for an approved manual experiment. CI runs the offline status map.
// The run UUID is compiled into both test builds. Never accept a service,
// account, profile, secret, keychain path or executable from the caller.
import Darwin
import Foundation
import Security

private enum ResultCode: Int32, Error {
    case verified = 0, interaction = 10, authenticationFailed = 11, missing = 12, invalid = 13
    case failed = 14, incompleteCleanup = 15, userCanceled = 16, missingEntitlement = 17

    static func check(_ status: OSStatus) throws {
        switch status {
        case errSecSuccess: return
        case errSecInteractionNotAllowed, errSecInteractionRequired: throw Self.interaction
        case errSecAuthFailed: throw Self.authenticationFailed
        case errSecUserCanceled: throw Self.userCanceled
        case errSecMissingEntitlement: throw Self.missingEntitlement
        case errSecItemNotFound: throw Self.missing
        default: throw Self.failed
        }
    }
}

#if STATUS_MAP_ONLY
// This build contains no store, generated identity, receipts or probe entry point.
@main private enum StatusMapCheck {
    static func main() {
        let cases: [(OSStatus, ResultCode, Int32)] = [
            (errSecSuccess, .verified, 0),
            (errSecInteractionNotAllowed, .interaction, 10),
            (errSecInteractionRequired, .interaction, 10),
            (errSecAuthFailed, .authenticationFailed, 11),
            (errSecItemNotFound, .missing, 12),
            (errSecParam, .failed, 14),
            (errSecUserCanceled, .userCanceled, 16),
            (errSecMissingEntitlement, .missingEntitlement, 17),
        ]
        for (status, expected, number) in cases {
            let result: ResultCode
            do {
                try ResultCode.check(status)
                result = .verified
            } catch let code as ResultCode {
                result = code
            } catch { exit(1) }
            guard result == expected, result.rawValue == number else { exit(1) }
        }
        guard ResultCode.invalid.rawValue == 13, ResultCode.incompleteCleanup.rawValue == 15 else {
            exit(1)
        }
        print("Offline probe status mapping OK")
    }
}
#else
private final class ProbeStore: RevisionStore {
    typealias Key = RevisionVault.Key
    let root = Bundle.main.bundleURL.deletingLastPathComponent()
    let chain: SecKeychain
    #if REBUILT
        let creator = false
    #else
        let creator = Bundle.main.bundleURL.lastPathComponent == "Original.app"
    #endif
    private var inserted = Set<Key>()
    private var attempted = Set<Key>()

    init() throws {
        var local: SecKeychain?
        try ResultCode.check(SecKeychainCopyDomainDefault(.user, &local))
        guard let local else { throw ResultCode.failed }
        chain = local
    }

    // An empty receipt records a completed insert, never the item value.
    // Keep it and the exact creator binary if cleanup needs attention.
    private func receipt(_ key: Key) -> URL {
        root.appendingPathComponent(key.slot.rawValue + ".created")
    }

    private func owns(_ key: Key) -> Bool {
        inserted.contains(key) || FileManager.default.fileExists(atPath: receipt(key).path)
    }

    private func query(_ key: Key, adding: Bool = false) throws -> [String: Any] {
        guard key.revision == runID, (adding ? creator && !owns(key) : owns(key)) else {
            throw ResultCode.invalid
        }
        var request: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecUseDataProtectionKeychain as String: false,
            kSecAttrSynchronizable as String: false,
            kSecAttrService as String: "io.github.ilhaformosa.Maverick.probe." + runID.uuidString,
            kSecAttrAccount as String: runID.uuidString + "." + key.slot.rawValue,
        ]
        if adding { request[kSecUseKeychain as String] = chain }
        else { request[kSecMatchSearchList as String] = [chain] }
        return request
    }

    func insert(_ value: Data, at key: Key) throws {
        var add = try query(key, adding: true)
        add[kSecValueData as String] = value
        try ResultCode.check(SecItemAdd(add as CFDictionary, nil))
        inserted.insert(key)
        try Data().write(to: receipt(key), options: .withoutOverwriting)
    }

    func read(_ key: Key) throws -> Data {
        var request = try query(key)
        request[kSecReturnData as String] = true
        request[kSecMatchLimit as String] = kSecMatchLimitOne
        var item: CFTypeRef?
        try ResultCode.check(SecItemCopyMatching(request as CFDictionary, &item))
        guard let data = item as? Data else { throw ResultCode.invalid }
        return data
    }

    func remove(_ key: Key) throws {
        guard creator, attempted.insert(key).inserted else { throw ResultCode.invalid }
        let request = try query(key) as CFDictionary
        let result = SecItemDelete(request)
        if result != errSecItemNotFound { try ResultCode.check(result) }
        guard SecItemCopyMatching(request, nil) == errSecItemNotFound else {
            throw ResultCode.incompleteCleanup
        }
        inserted.remove(key)
        let file = receipt(key)
        if FileManager.default.fileExists(atPath: file.path) { try FileManager.default.removeItem(at: file) }
    }

    func cleanup(_ index: RevisionVault.Index) -> Bool {
        var complete = true
        for key in [index.next, index.active].compactMap({ $0 }) where owns(key) {
            do { try remove(key) } catch { complete = false }
        }
        return complete
    }

    func compare(_ build: String, expected: Data) throws {
        let input = Pipe()
        try input.fileHandleForWriting.write(contentsOf: expected)
        try input.fileHandleForWriting.close()
        let child = Process()
        child.executableURL = root.appendingPathComponent(build + ".app/Contents/MacOS/Probe")
        child.arguments = ["--compare"]
        child.standardInput = input
        child.standardOutput = FileHandle.nullDevice
        child.standardError = FileHandle.nullDevice
        child.environment = ["LC_ALL": "C"]
        try child.run()
        child.waitUntilExit()
        guard child.terminationReason == .exit, let result = ResultCode(rawValue: child.terminationStatus) else {
            throw ResultCode.failed
        }
        if result != .verified { throw result }
    }
}

@main private enum Probe {
    static func main() {
        let result = run()
        print("probe \(result)")
        exit(result.rawValue)
    }

    private static func run() -> ResultCode {
        let command = CommandLine.arguments.dropFirst()
        guard command.count == 1, let mode = command.first,
            ["--exercise", "--compare", "--cleanup"].contains(mode),
            getuid() != 0, getenv("CI") == nil, getenv("GITHUB_ACTIONS") == nil
        else { return .invalid }
        // Legacy file-based ACL requests need this process-local switch.
        // An LAContext alone cannot suppress the legacy unlock prompt.
        do {
            var prior: DarwinBoolean = true
            try ResultCode.check(SecKeychainGetUserInteractionAllowed(&prior))
            try ResultCode.check(SecKeychainSetUserInteractionAllowed(false))
            defer { _ = SecKeychainSetUserInteractionAllowed(prior.boolValue) }
            var enabled: DarwinBoolean = true
            try ResultCode.check(SecKeychainGetUserInteractionAllowed(&enabled))
            guard !enabled.boolValue else { return .failed }
            let store = try ProbeStore()
            let vault = RevisionVault(store: store)
            let index = RevisionVault.Index(
                active: .init(revision: runID, slot: .active), next: .init(revision: runID, slot: .next))
            if mode == "--compare" {
                let expected = try FileHandle.standardInput.readToEnd()
                guard let expected, expected.count == 72 else { return .invalid }
                let actual = try vault.resolve(index, for: runID, scheduled: true)
                guard let next = actual.next, actual.active + next == expected else { return .invalid }
                return .verified
            }
            guard store.creator else { return .invalid }
            var outcome = ResultCode.verified
            if mode == "--exercise" {
                do {
                    let active = Data(UUID().uuidString.utf8)
                    let next = Data(UUID().uuidString.utf8)
                    _ = try vault.stage(.init(active: active, next: next), for: runID)
                    print("creator verified")
                    for (step, build) in [
                        ("relaunch", "Original"), ("copy", "Copy"), ("rebuild", "Update"), ("rollback", "Original"),
                    ] {
                        print("checking \(step)")
                        try store.compare(build, expected: active + next)
                        print("\(step) verified")
                    }
                } catch {
                    outcome = error as? ResultCode ?? .invalid
                }
            }
            guard store.cleanup(index) else {
                print("operation \(outcome)")
                return .incompleteCleanup
            }
            print("cleanup verified")
            return outcome
        } catch {
            return error as? ResultCode ?? .invalid
        }
    }
}
#endif
