import AppKit
import UniformTypeIdentifiers

enum AddressPart: String, CaseIterable {
    case host = "Host"
    case port = "Port"
    case full = "Full address"

    func field(for entry: ActivityCheck.Entry) -> String {
        "\(entry.rawValue) \(rawValue.lowercased())"
    }

    func value(in address: String) -> String {
        guard let colon = address.lastIndex(of: ":") else { return address }
        switch self {
        case .full: return address
        case .host: return String(address[..<colon]).trimmingCharacters(in: CharacterSet(charactersIn: "[]"))
        case .port: return String(address[address.index(after: colon)...])
        }
    }
}

extension ClientModel {
    func copySOCKS() {
        guard let address = availableListeners?.socks else {
            addressCopy = nil
            return
        }
        copyAddress(address)
    }

    @discardableResult
    func copyAddress(
        _ address: String, part: AddressPart = .full, isDNS: Bool = false, to board: NSPasteboard = .general
    ) -> Bool {
        addressCopy = nil
        guard let listeners = availableListeners else { return false }
        // A UDP DNS relay can share the same address and port as a TCP proxy.
        if isDNS {
            guard address == listeners.dns else { return false }
        } else {
            guard address == listeners.socks || address == listeners.http else { return false }
        }
        let value = part.value(in: address)
        board.clearContents()
        guard board.setString(value, forType: .string) else { return false }
        if !isDNS { guideEntry = address == listeners.http ? .http : .socks }
        notice = nil
        addressCopy = (value, isDNS ? nil : part.field(for: guideEntry))
        return true
    }

    func saveReport() {
        guard canExportSummary else { return }
        guard let snapshot = try? prepareExport() else {
            issue = .report
            return
        }
        let panel = NSSavePanel()
        panel.canCreateDirectories = true
        panel.allowedContentTypes = [.json]
        panel.nameFieldStringValue = "Maverick-summary.json"
        panel.message = snapshot.description
            + "\nChoose a new file. Includes counts, timing and error categories. Excludes addresses, names and credentials."
        if panel.runModal() == .OK, let destination = panel.url {
            do { try export(to: destination, snapshot: snapshot) } catch { issue = .report }
        }
    }
}
