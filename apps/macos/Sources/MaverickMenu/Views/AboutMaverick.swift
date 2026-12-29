import SwiftUI

struct BuildLabel: View {
    let summary: String

    init(core: String, info: [String: Any] = Bundle.main.infoDictionary ?? [:]) {
        func value(_ key: String) -> String {
            guard let text = info[key] as? String, !text.isEmpty else { return "unavailable" }
            return text
        }
        let menu = value("CFBundleShortVersionString")
        let build = value("CFBundleVersion")
        summary = "Menu \(menu) · Build \(build) · Core \(core.isEmpty ? "unavailable" : core) · Experimental"
    }

    var body: some View {
        Text(verbatim: summary)
            .font(.caption).monospacedDigit().foregroundStyle(.secondary)
            .fixedSize(horizontal: false, vertical: true)
            .frame(minWidth: 120, alignment: .leading)
            .help("About Maverick shows both source revisions and the signing method.")
    }
}

struct AboutMenuButton: View {
    @Environment(\.openWindow) private var openWindow

    var body: some View {
        Button("About Maverick") {
            openWindow(id: "about")
            NSApp.activate(ignoringOtherApps: true)
        }
    }
}

struct AboutMaverick: View {
    private func field(_ key: String) -> String {
        Bundle.main.object(forInfoDictionaryKey: key) as? String ?? "Unavailable"
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                HStack(spacing: 14) {
                    BrandMark().frame(width: 60, height: 60).accessibilityHidden(true)
                    VStack(alignment: .leading, spacing: 4) {
                        Text("Maverick Menu").font(.title2.bold())
                        Text("Version \(field("CFBundleShortVersionString")) · Build \(field("CFBundleVersion"))")
                            .monospacedDigit()
                        if let stamp = TimeInterval(field("CFBundleVersion")) {
                            Text(Date(timeIntervalSince1970: stamp).formatted(date: .abbreviated, time: .standard))
                                .font(.callout).foregroundStyle(.secondary)
                        }
                        Text("\(field("MaverickChannel")) · \(field("MaverickSignature")) signing")
                            .foregroundStyle(.secondary)
                    }
                }
                Text("Experimental local client. This build has no Developer ID or Apple notarization.")
                    .font(.callout).foregroundStyle(.secondary)
                identifier("Menu source", field("MaverickMenuRevision"))
                Divider()
                Text("Core \(field("MaverickCoreVersion")) · \(field("MaverickCoreOrigin"))")
                    .font(.headline)
                identifier("Core source", field("MaverickCoreRevision"))
                identifier("Core program SHA-256", field("MaverickCoreSHA256"))
                if field("MaverickChannel") == "Local delivery" {
                    Text("Verify the original ZIP against its separate .sha256 file before installing it.")
                        .font(.callout).foregroundStyle(.secondary)
                }
            }
            .textSelection(.enabled)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(22)
        }
        .frame(minWidth: 430, minHeight: 340)
    }

    private func identifier(_ label: String, _ value: String) -> some View {
        VStack(alignment: .leading, spacing: 5) {
            Text(label).font(.callout.weight(.medium))
            // A visible line-break hyphen would change a hand-copied digest.
            Text(verbatim: value)
                .font(.system(.callout, design: .monospaced))
                .lineLimit(1)
                .minimumScaleFactor(0.72)
                .allowsTightening(false)
        }
        .accessibilityElement(children: .combine)
    }
}
