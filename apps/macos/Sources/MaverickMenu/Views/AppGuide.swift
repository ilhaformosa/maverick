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
                        Text("1. Find that app’s proxy settings").font(.headline)
                        Text(
                            "Save the app’s current settings. Choose manual SOCKS5 or HTTP CONNECT if supported. Leave system settings alone."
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
                        if client.temporary || client.changedPorts {
                            Label("Check these ports again after restarting.", systemImage: "clock")
                        }
                        Text("2. Send a request").font(.headline)
                        if http {
                            Text(
                                "Choose an app with HTTP CONNECT support. Plain HTTP forwarding is unavailable."
                            )
                        } else {
                            Text(
                                "No local login is needed. Choose proxy DNS if available. Local lookups can bypass SOCKS5."
                            )
                        }
                        Text(
                            "Look for a reply in the app and compare Activity here. Maverick cannot identify apps or verify their DNS choices."
                        )
                        Text("3. Restore your settings").font(.headline)
                        Text(
                            "Restore the app’s settings before stopping Maverick to avoid losing access. Apps without their own proxy option cannot use this setup."
                        )
                        Text(
                            "Some tools use SOCKS5h for remote DNS."
                        )
                        .font(.callout).foregroundStyle(.secondary)
                    } else {
                        Text("The proxy is stopped. Start it again for the current addresses.")
                    }
                }.frame(maxWidth: .infinity, alignment: .leading).padding(2)
            }
            HStack {
                if let copied {
                    Label("Copied \(copied)", systemImage: "checkmark").foregroundStyle(.secondary)
                }
                Spacer()
                Button("Done") { dismiss() }.keyboardShortcut(.defaultAction)
            }
        }.padding(24).frame(width: 550, height: 565)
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
