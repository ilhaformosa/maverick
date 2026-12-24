import SwiftUI

struct AppGuide: View {
    @Bindable var client: ClientModel
    @Environment(\.dismiss) private var dismiss
    @State private var http = false
    @State private var copied: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Label("Use in an App", systemImage: "square.on.square").font(.title2.bold())
            ScrollView {
                VStack(alignment: .leading, spacing: 11) {
                    if let endpoints = client.listeners {
                        if client.availableListeners != nil {
                            Text("1. Choose a listener and copy its address").font(.headline)
                            Text(
                                "Keep a copy of the app’s current settings. Choose a manual proxy inside that app. Leave system settings alone."
                            )
                            if let address = endpoints.http {
                                Picker("Proxy type", selection: $http) {
                                    Text("SOCKS5").tag(false)
                                    Text("HTTP CONNECT").tag(true)
                                }.pickerStyle(.segmented).labelsHidden()
                                    .onChange(of: http) { copied = nil }
                                fields(http ? address : endpoints.socks)
                            } else {
                                fields(endpoints.socks)
                            }
                            if let message = client.portNotice {
                                Label(message, systemImage: "clock")
                                ForEach(client.portChanges, id: \.self) { change in
                                    Text(change).font(.callout).monospacedDigit()
                                }
                            }
                            Text("2. Set the proxy in your app").font(.headline)
                            if http {
                                Text(
                                    "Use HTTP CONNECT for a tunnel. Plain HTTP forwarding is unavailable."
                                )
                            } else {
                                Text(
                                    "Use SOCKS5 without a local login. Choose proxy DNS if available. Local lookups can bypass the proxy."
                                )
                            }
                        } else {
                            Label("Status unavailable. Wait for fresh addresses before changing your app.",
                                systemImage: "clock")
                            HStack {
                                Button("Refresh Status") { client.refresh() }
                                Button("View Activity") {
                                    dismiss()
                                    client.showActivity = true
                                }
                                Button("Stop Proxy") { client.stop() }
                            }
                        }
                        Text("3. Send a request in your app").font(.headline)
                        Text("Start the check, then open a new connection. Confirm that the result reaches your app.")
                            .fixedSize(horizontal: false, vertical: true)
                        AppTrafficCheck(client: client, entry: http ? .http : .socks).id(http)
                        if client.availableListeners != nil {
                            DisclosureGroup("Examples for Firefox and curl") {
                                VStack(alignment: .leading, spacing: 8) {
                                    if !http {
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
                                    let address = http ? (endpoints.http ?? endpoints.socks) : endpoints.socks
                                    Text(
                                        http
                                            ? "--proxy http://\(address) --proxytunnel"
                                            : "--socks5-hostname \(address)"
                                    )
                                    .font(.system(.body, design: .monospaced))
                                    .textSelection(.enabled)
                                }
                                .frame(maxWidth: .infinity, alignment: .leading).padding(.vertical, 6)
                            }
                        }
                        Text("4. Restore your settings").font(.headline)
                        Text(
                            "Restore the app’s settings before stopping Maverick to avoid losing access. Apps without their own proxy option cannot use this setup."
                        )
                    } else {
                        Text("The proxy is no longer listening. Any unfinished check was interrupted. Restore your app’s settings.")
                    }
                }.frame(maxWidth: .infinity, alignment: .leading).padding(2)
            }
            HStack {
                if let copied, client.availableListeners != nil {
                    Label("Copied \(copied)", systemImage: "checkmark").foregroundStyle(.secondary)
                }
                Spacer()
                Button("Done") { dismiss() }.keyboardShortcut(.defaultAction)
            }
        }.padding(22).frame(minWidth: 430, idealWidth: 550, minHeight: 410, idealHeight: 580)
    }

    private func fields(_ address: String) -> some View {
        GroupBox {
            VStack(spacing: 10) {
                ForEach(AddressPart.allCases, id: \.self) { part in
                    HStack {
                        Text(part.rawValue)
                        Spacer()
                        Text(part.value(in: address)).monospaced().textSelection(.enabled)
                        Button {
                            if client.copyAddress(address, part: part) { copied = part.rawValue.lowercased() }
                        } label: {
                            Label("Copy \(part.rawValue.lowercased())", systemImage: "doc.on.doc")
                                .labelStyle(.iconOnly)
                        }.help("Copy \(part.rawValue.lowercased())")
                    }
                }
            }.padding(8)
        }
    }
}
