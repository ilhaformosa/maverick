import AppKit
import UniformTypeIdentifiers

@MainActor
enum Files {
    static func choose(_ message: String) async -> URL? {
        let panel = NSOpenPanel()
        panel.message = message
        panel.allowsMultipleSelection = false
        panel.canChooseDirectories = false
        panel.canChooseFiles = true
        // Keep the import window attached while the file picker closes.
        guard let window = NSApp.keyWindow,
            await panel.beginSheetModal(for: window) == .OK
        else { return nil }
        return panel.url
    }
}

enum AddressPart: String, CaseIterable {
    case host = "Host"
    case port = "Port"
    case full = "Full address"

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
        if let address = listeners?.socks { copyAddress(address) }
    }

    @discardableResult
    func copyAddress(_ address: String, part: AddressPart = .full, to board: NSPasteboard = .general) -> Bool {
        guard let listeners, [listeners.socks, listeners.http, listeners.dns].contains(address) else {
            return false
        }
        let value = part.value(in: address)
        board.clearContents()
        guard board.setString(value, forType: .string) else { return false }
        if !guide { notice = "Copied \(value) to the clipboard." }
        return true
    }

    func saveReport() {
        guard report != nil else { return }
        let panel = NSSavePanel()
        panel.canCreateDirectories = true
        panel.allowedContentTypes = [.json]
        panel.nameFieldStringValue = "Maverick-summary.json"
        panel.message =
            "Choose a new file. Includes transport counts, timing and error categories. Excludes addresses, names and credentials."
        if panel.runModal() == .OK, let destination = panel.url {
            do { try export(to: destination) } catch { issue = .report }
        }
    }
}
