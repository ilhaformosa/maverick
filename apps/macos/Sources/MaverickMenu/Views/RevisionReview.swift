import SwiftUI

/// Pins are configured certificate requirements, never values learned from a connection.
struct PinDetails: View {
    let identity: CheckResult.Identity

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            if let pin = identity.serverPin { fingerprint("Server certificate", pin) }
            if let pin = identity.originPin { fingerprint("Protected origin certificate", pin) }
            Text("Compare each complete value with the operator through a trusted channel.")
                .font(.caption).foregroundStyle(.secondary)
        }.frame(maxWidth: .infinity, alignment: .leading)
    }

    private func fingerprint(_ name: String, _ pin: String) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(name).fontWeight(.medium)
            Text(pin).font(.system(.callout, design: .monospaced)).textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
        }
    }
}

struct RevisionReview: View {
    let previous: Preview
    let proposed: Preview
    let changes: [Change]

    var body: some View {
        GroupBox {
            VStack(alignment: .leading, spacing: 10) {
                if changes.allSatisfy({ $0 == .listeners }) && previous.identity.listeners == proposed.identity.listeners {
                    Label("Same reviewed settings", systemImage: "equal.circle")
                }
                if let caution = proposed.protectionWarning(from: previous) {
                    Label(caution, systemImage: "exclamationmark.triangle.fill")
                        .foregroundStyle(.orange).fontWeight(.medium)
                }
                forGroup(
                    "Trust and protection",
                    [
                        .roots, .outerCA, .outerPin, .originCA, .originPin,
                        .intermediary, .keyExchange, .authentication,
                    ])
                forGroup("Identity and access", [.address, .name, .origin, .tunnel, .credential])
                forGroup("Connection and settings", [.transport, .settings])
                if previous.identity.listeners != proposed.identity.listeners {
                    Text("Local addresses").font(.headline)
                    let old = previous.identity.listeners
                    let new = proposed.identity.listeners
                    ForEach(new.changes(from: old), id: \.self) { change in
                        Text(change).monospacedDigit()
                    }
                    Text("Check the new addresses at startup.")
                }
                if changes.contains(.outerPin) || changes.contains(.originPin) {
                    if previous.identity.serverPin != nil || previous.identity.originPin != nil {
                        DisclosureGroup("Previous certificate pins") {
                            PinDetails(identity: previous.identity)
                        }
                    }
                }
            }.font(.callout).fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading).padding(8)
        }
    }

    @ViewBuilder private func forGroup(_ title: String, _ kinds: [Change]) -> some View {
        let changed = kinds.filter(changes.contains)
        if !changed.isEmpty {
            Text(title).font(.headline)
            ForEach(changed, id: \.rawValue) { change in
                switch change {
                case .address: difference(change, previous.identity.address, proposed.identity.address)
                case .name: difference(change, previous.identity.name, proposed.identity.name)
                case .origin:
                    difference(change, previous.identity.origin ?? "None", proposed.identity.origin ?? "None")
                case .intermediary:
                    difference(change, previous.policy.intermediary.title, proposed.policy.intermediary.title)
                case .roots: difference(change, previous.trust.roots.label, proposed.trust.roots.label)
                case .keyExchange: difference(change, previous.exchange, proposed.exchange)
                case .authentication:
                    if previous.binding != proposed.binding {
                        DetailRow("Channel binding", value: previous.binding + " → " + proposed.binding)
                    }
                    Text("Confirm the new authentication requirements and activation times.")
                case .transport:
                    difference(change, previous.transportDescription, proposed.transportDescription)
                case .credential:
                    Text("Access credentials changed. Keep the old copy only while authorized.")
                case .outerPin: requirement(change, previous.trust.outerPin, proposed.trust.outerPin)
                case .originPin: requirement(change, previous.trust.originPin, proposed.trust.originPin)
                case .outerCA: requirement(change, previous.trust.outerCa, proposed.trust.outerCa)
                case .originCA: requirement(change, previous.trust.originCa, proposed.trust.originCa)
                default: DetailRow(change.label, value: "Changed")
                }
            }
        }
    }

    private func requirement(_ change: Change, _ old: Bool, _ new: Bool) -> some View {
        DetailRow(change.label, value: old == new ? "Replaced" : (new ? "Added" : "Removed"))
    }

    private func difference(_ change: Change, _ old: String, _ new: String) -> some View {
        DetailRow(change.label, value: old == new ? "Changed" : "\(old) → \(new)")
    }
}
