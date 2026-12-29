import SwiftUI

struct AppGuide: View {
    @Bindable var client: ClientModel
    private enum Anchor { case check }

    var body: some View {
        ScrollViewReader { reader in
            guide(reader)
        }
    }

    private func guide(_ reader: ScrollViewProxy) -> some View {
        let entry = client.guideEntry
        return VStack(alignment: .leading, spacing: 16) {
            Label("Use in an App", systemImage: "square.on.square").font(.title2.bold())
            OnceSwitchNotice(client: client)
            ScrollView {
                VStack(alignment: .leading, spacing: 11) {
                    if let endpoints = client.listeners {
                        let address = entry == .http ? client.availableListeners?.http : client.availableListeners?.socks
                        if let address {
                            Text("1. Copy the \(entry.rawValue) settings").font(.headline)
                            Text(
                                "Note your app’s current settings. Leave system settings alone. Copy Host and Port separately, or Full address if the app takes both together."
                            )
                            if endpoints.http != nil {
                                Picker("Proxy type", selection: $client.guideEntry) {
                                    Text("SOCKS5").tag(ActivityCheck.Entry.socks)
                                    Text("HTTP CONNECT").tag(ActivityCheck.Entry.http)
                                }.pickerStyle(.segmented).labelsHidden()
                                if let checked = client.trafficCheck.entry, checked != entry {
                                    Text(client.trafficCheck.phase.running
                                        ? "Still checking \(checked.rawValue). End that check to start one for \(entry.rawValue)."
                                        : "The last check was for \(checked.rawValue). The next check will use \(entry.rawValue).")
                                        .fixedSize(horizontal: false, vertical: true)
                                }
                            } else {
                                Text("HTTP CONNECT is off for this profile. Use SOCKS5 in your app.")
                            }
                            fields(address)
                            if let message = client.portNotice {
                                Label(message, systemImage: "clock")
                                ForEach(client.portChanges, id: \.self) { change in
                                    Text(change).font(.callout).monospacedDigit()
                                }
                            }
                            Text("2. Set a manual proxy in your app").font(.headline)
                            if entry == .http {
                                Text(
                                    "Use the HTTP CONNECT port for tunnels. Plain HTTP forwarding is unavailable."
                                )
                            } else {
                                Text(
                                    "Use the SOCKS5 port without a local login. Choose proxy DNS if available. Local lookups can bypass the proxy."
                                )
                                if client.report?.configured.udpAllowed == DatagramPolicy.none {
                                    Text("This profile supports TCP only. UDP is unavailable.")
                                }
                            }
                            Text("3. Check for traffic").font(.headline)
                            Text("Start the optional check. Open a new connection in your app during the countdown. Return here for the final reading.")
                                .fixedSize(horizontal: false, vertical: true)
                        } else {
                            Label("Status unavailable. Refresh before changing settings or starting a new check.",
                                systemImage: "clock")
                            HStack {
                                Button("Refresh Status") { client.refresh() }
                                Button("Stop Proxy") { client.stop() }
                            }
                        }
                        AppTrafficCheck(client: client, entry: entry) {
                            reader.scrollTo(Anchor.check, anchor: .center)
                        }.id(Anchor.check)
                        if let address {
                            DisclosureGroup("Examples for Firefox and curl") {
                                VStack(alignment: .leading, spacing: 8) {
                                    if entry == .socks {
                                        Text(
                                            "Firefox · Open Settings, then General and Network Settings. Choose manual configuration. Paste the host under SOCKS Host and the number under Port. Select SOCKS v5 and proxy DNS if available."
                                        )
                                    } else {
                                        Text(
                                            "For Firefox, switch this guide to SOCKS5 for separate host and port instructions."
                                        )
                                    }
                                    Text(
                                        "curl · Use this option for one request to a destination you trust. Removing the option restores curl’s usual behavior."
                                    )
                                    Text(
                                        entry == .http
                                            ? "--proxy http://\(address) --proxytunnel"
                                            : "--socks5-hostname \(address)"
                                    )
                                    .font(.system(.body, design: .monospaced))
                                    .textSelection(.enabled)
                                }
                                .frame(maxWidth: .infinity, alignment: .leading).padding(.vertical, 6)
                            }
                        }
                        Text("Before stopping").font(.headline)
                        Text(
                            "Restore the app’s settings before stopping Maverick to avoid losing access. Apps without their own proxy option cannot use this setup."
                        )
                    } else {
                        Text("The proxy is no longer listening. Any unfinished check was interrupted. Restore your app’s settings.")
                    }
                }.frame(maxWidth: .infinity, alignment: .leading).padding(2)
            }
            HStack {
                if let copied = client.guideCopy {
                    Label("Copied \(copied)", systemImage: "checkmark").foregroundStyle(.secondary)
                }
                Spacer()
                if client.trafficCheck.phase.running {
                    Button("End Check and Close") { client.guide = false }.keyboardShortcut(.cancelAction)
                } else {
                    if client.trafficCheck.endedAt != nil || client.statusOverdue {
                        Button("View Activity") {
                            client.guide = false
                            client.showActivity = true
                        }
                    }
                    Button("Done") { client.guide = false }.keyboardShortcut(.defaultAction)
                }
            }
        }.padding(22).frame(minWidth: 430, idealWidth: 550, minHeight: 410, idealHeight: 580)
    }

    private func fields(_ address: String) -> some View {
        GroupBox {
            VStack(spacing: 10) {
                ForEach(AddressPart.allCases, id: \.self) { part in
                    let field = part.field(for: client.guideEntry)
                    HStack {
                        Text(part.rawValue)
                        Spacer()
                        Text(part.value(in: address)).monospaced().textSelection(.enabled)
                        Button {
                            if client.copyAddress(address, part: part) {
                                AccessibilityNotification.Announcement("Copied \(field)").post()
                            }
                        } label: {
                            Label("Copy \(field)", systemImage: "doc.on.doc")
                                .labelStyle(.iconOnly)
                        }
                        .keyboardShortcut(KeyEquivalent(part.shortcut), modifiers: .command)
                        .help("Copy \(field) (⌘\(String(part.shortcut)))")
                    }
                }
            }.padding(8)
        }
    }
}

private extension AddressPart {
    var shortcut: Character {
        switch self {
        case .host: "1"
        case .port: "2"
        case .full: "3"
        }
    }
}
