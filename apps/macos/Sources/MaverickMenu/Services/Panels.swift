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

extension ClientModel {
    func copySOCKS() {
        if let address = listeners?.socks { copyAddress(address) }
    }

    func copyAddress(_ address: String, to board: NSPasteboard = .general) {
        guard let listeners, [listeners.socks, listeners.http, listeners.dns].contains(address) else { return }
        board.clearContents()
        if board.setString(address, forType: .string) {
            notice = "Copied \(address) to the clipboard."
        }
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
