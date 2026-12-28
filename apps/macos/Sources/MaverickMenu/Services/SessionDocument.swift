import CryptoKit
import Darwin
import Foundation

/// The private document lives only between review and the user's decision.
/// The command's JSON, the catalog and exported summaries never contain it.
struct SessionDocument: Sendable, Equatable {
    private static let version: [UInt8] = [0x4D, 0x56, 0x53, 1]
    private static let maximum = 1024 * 1024
    private let bytes: Data

    init(frame: Data) throws {
        guard frame.count >= 8, frame.starts(with: Self.version) else { throw LocalIssue.session }
        let size = frame.dropFirst(4).prefix(4).reduce(0) { ($0 << 8) | Int($1) }
        guard (1...Self.maximum).contains(size), frame.count == size + 8 else { throw LocalIssue.session }
        bytes = frame.dropFirst(8)
    }

    func matches(_ file: URL) -> Bool {
        guard let attributes = try? FileManager.default.attributesOfItem(atPath: file.path),
            attributes[.type] as? FileAttributeType == .typeRegular,
            attributes[.size] as? Int == bytes.count,
            let existing = try? Data(contentsOf: file)
        else { return false }
        return bytes == existing
    }

    func save(to file: URL) throws { try writePrivate(bytes, to: file) }

    // Bind a reply to the exact private frame and public trust files used
    // at startup. A fresh key for each run keeps the comparison local to
    // this trial. Neither a reusable identifier nor the document is saved.
    struct Trial {
        private let key: SymmetricKey
        private let document: HashedAuthenticationCode<SHA256>
        private let certificates: [SHA256Digest]
        private let schedule: CheckResult.CredentialSchedule?

        var activation: Date? {
            guard let schedule, schedule.automatic, let at = schedule.nextAt else { return nil }
            return Date(timeIntervalSince1970: TimeInterval(at))
        }

        func credentialIsCurrent(at date: Date) -> Bool {
            guard let schedule else { return false }
            guard let activation else { return !schedule.automatic }
            return schedule.usingNext == (date >= activation)
        }

        init(_ review: Candidate) throws {
            let key = SymmetricKey(size: .bits256)
            self.key = key
            schedule = review.preview.identity.credentialSchedule
            document = HMAC<SHA256>.authenticationCode(for: review.document.bytes, using: key)
            certificates = try Self.certificates(in: review)
        }

        func matches(_ review: Candidate) throws -> Bool {
            try HMAC<SHA256>.isValidAuthenticationCode(document, authenticating: review.document.bytes, using: key)
                && certificates == Self.certificates(in: review)
        }

        private static func certificates(in review: Candidate) throws -> [SHA256Digest] {
            try review.certificates.map { SHA256.hash(data: try Data(contentsOf: $0)) }
        }
    }

    func send(to input: FileHandle) throws {
        var header = Data(Self.version)
        var length = UInt32(bytes.count).bigEndian
        withUnsafeBytes(of: &length) { header.append(contentsOf: $0) }
        try input.write(contentsOf: header)
        try input.write(contentsOf: bytes)
    }

    static func receive(from socket: FileHandle) throws -> Self? {
        var frame = Data()
        while let part = try socket.read(upToCount: 32 * 1024), !part.isEmpty {
            guard frame.count + part.count <= maximum + 8 else { throw LocalIssue.session }
            frame.append(part)
        }
        // Validation failures return only the ordinary redacted result.
        return frame.isEmpty ? nil : try Self(frame: frame)
    }
}

/// A link on stdin ends with a half-close. File reviews have no input. The checked
/// document travels back on the same anonymous socket. No listening port.
struct ReviewChannel {
    let child, parent: FileHandle

    init() throws {
        var descriptors = [Int32](repeating: -1, count: 2)
        guard socketpair(AF_UNIX, SOCK_STREAM, 0, &descriptors) == 0 else { throw LocalIssue.session }
        child = FileHandle(fileDescriptor: descriptors[0], closeOnDealloc: true)
        parent = FileHandle(fileDescriptor: descriptors[1], closeOnDealloc: true)
        try parent.prepareForChild()
    }

    func exchange(_ link: Data?) throws -> SessionDocument? {
        try child.close()
        defer { try? parent.close() }
        // A file review can finish before we get here. Shutting down an
        // already disconnected socket would discard the queued response.
        if let link {
            try parent.write(contentsOf: link)
            guard shutdown(parent.fileDescriptor, SHUT_WR) == 0 else { throw LocalIssue.session }
        }
        return try SessionDocument.receive(from: parent)
    }
}
