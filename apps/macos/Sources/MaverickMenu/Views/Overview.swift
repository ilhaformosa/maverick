import SwiftUI

struct Overview: View {
    let client: ClientModel

    var body: some View {
        if let warning = client.earlierSessionWarning {
            Label(warning, systemImage: "clock.badge.exclamationmark")
                .font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
        }
        if client.usingOnce {
            Label("Stopping clears this one-time profile and its activity. Exported summaries stay on disk.", systemImage: "clock")
                .font(.callout).fixedSize(horizontal: false, vertical: true)
            if let role = client.revisionStatus {
                Text(role).font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            }
        } else if let item = client.catalog.selected,
            item.isTrial || (item.preferred != true && client.catalog.revisions(of: item).count > 1)
        {
            RevisionChoice(client: client, item: item)
        } else if let role = client.revisionStatus {
            Text(role).font(.headline).fixedSize(horizontal: false, vertical: true)
        }
        if let ports = client.availableListeners {
            TimelineView(.periodic(from: .now, by: 4)) { _ in
                if let summary = client.summary(at: .now) {
                    SessionEvidence(summary: summary)
                }
            }
            ViewThatFits(in: .horizontal) {
                HStack { liveActions }.fixedSize()
                VStack(alignment: .leading, spacing: 8) { liveActions }
            }
            GroupBox {
                VStack(alignment: .leading, spacing: 10) {
                    address("SOCKS5", ports.socks)
                    if let http = ports.http {
                        Divider()
                        address("HTTP CONNECT", http)
                    } else {
                        Text("HTTP CONNECT is off. Use SOCKS5 in your app.")
                            .font(.callout).foregroundStyle(.secondary)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    if let dns = ports.dns {
                        Divider()
                        address("DNS relay", dns, isDNS: true)
                    }
                    if let message = client.portNotice {
                        Label(message, systemImage: "clock")
                            .font(.callout).fixedSize(horizontal: false, vertical: true)
                        ForEach(client.portChanges, id: \.self) { change in
                            Text(change).font(.callout).monospacedDigit()
                        }
                    }
                }.padding(8)
            }
            Text(
                "These ports are local to this Mac. Any app with access can use them. Restore your app’s settings before stopping."
            )
            .foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
        } else if client.phase == .running {
            Label("Status unavailable. Refresh before setting up an app.", systemImage: "clock")
            HStack {
                Button("Refresh Status") { client.refresh() }
                Button("View Activity") { client.showActivity = true }
            }
        } else if let preview = client.preview {
            if client.phase == .stopped {
                if client.canRetryWithFreePorts {
                    if client.issue != .libraryChanged {
                        Text("If the port is still busy, choose Use Free Ports Once in the Proxy menu or save local port preferences.")
                    }
                    Button("Change Ports…") {
                        if let item = client.catalog.selected {
                            client.beginImport(updating: item, ports: true)
                        }
                    }.disabled(!client.canManage)
                } else if client.issue == nil && !client.hasReport && !client.libraryNeedsReload
                    && client.profileReviewGuidance == nil
                {
                    Label("Profile checked offline", systemImage: "checkmark.circle")
                        .font(.headline)
                    Text(
                        "Start the proxy, then choose Use in an App. Send a new request and check the result in that app."
                    )
                    .foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                }
                if client.hasReport && !client.reportFromEarlierSession {
                    Label(
                        "Restore your app’s settings if you’re finished. See Activity for the last session.",
                        systemImage: "clock"
                    )
                    .font(.callout).foregroundStyle(.secondary)
                }
            }
            ProfileSummary(preview: preview, compact: true)
        } else if client.catalog.selected != nil && !client.busy {
            if !client.libraryNeedsReload && client.profileReviewGuidance == nil {
                Text("Choose Start Proxy to check and use this profile. Recheck Profile inspects it offline.")
                HStack {
                    Button("Recheck Profile") { client.reviewCurrent() }.disabled(!client.canManage)
                    Button("Manage Profiles…") { client.showLibrary = true }.disabled(!client.canOpenProfileSheet)
                }
            }
        } else if !client.busy && !client.libraryNeedsReload {
            ContentUnavailableView(
                "Choose a profile", systemImage: "doc.text",
                description: Text(
                    "Select a saved profile or import a new one. Deselecting keeps its files and credentials."))
        }
    }

    @ViewBuilder private var liveActions: some View {
        Button {
            if client.availableListeners != nil { client.guide = true }
        } label: {
            Label("Use in an App…", systemImage: "square.on.square")
        }.buttonStyle(.borderedProminent).help("Copy a host or port and set up one app (⌘ U)")
        Button("View Activity") { client.showActivity = true }
    }

    private func address(_ name: String, _ address: String, isDNS: Bool = false) -> some View {
        let title = Text(name).fontWeight(.medium)
        let value = Text(address).monospaced().textSelection(.enabled)
        let actions = HStack {
            Button("Copy Port") { client.copyAddress(address, part: .port, isDNS: isDNS) }
                .controlSize(.small).accessibilityLabel("Copy \(name) port")
            Button {
                client.copyAddress(address, isDNS: isDNS)
            } label: {
                Label("Copy \(name) address", systemImage: "doc.on.doc").labelStyle(.iconOnly)
            }.buttonStyle(.borderless).help("Copy \(name) address")
        }
        return ViewThatFits(in: .horizontal) {
            HStack {
                title
                Spacer(minLength: 8)
                value
                actions
            }
            VStack(alignment: .leading, spacing: 3) {
                HStack {
                    title
                    Spacer(minLength: 8)
                    actions
                }
                value
            }
        }
    }
}

private struct RevisionChoice: View {
    let client: ClientModel
    let item: Profile
    @State private var confirming = false

    private var guidance: String? {
        // The dashboard keeps recovery steps visible even after dismissing a message.
        if client.libraryNeedsReload || client.profileReviewGuidance != nil { return nil }
        if client.requiresNewTrial {
            return client.phase == .stopped
                ? "Verify the selection in Manage Profiles. Start a new run and confirm a fresh reply in your app."
                : "Restore your app’s settings and stop the proxy. Verify the selection in Manage Profiles before starting a new run."
        }
        if client.canPrefer {
            return "Reply recorded in the latest run. Confirm it worked in your app before making this revision preferred."
        }
        if client.statusOverdue { return "Wait for a fresh status before confirming this revision." }
        if client.replySaveFailed { return "The reply time could not be saved. Review the history warning." }
        if !client.reportFromEarlierSession, let summary = client.summary(at: .now) {
            let listeners = summary.waitingForReplyAfterFailure
            if !listeners.isEmpty {
                let names = listeners.joined(separator: ", ")
                return client.phase == .running
                    ? "Open a new TCP connection on \(names) and confirm the reply in your app."
                    : "Start this revision again and check for a new TCP reply on \(names)."
            }
            if summary.udpRecoveryUnknown {
                return "A UDP session failed to open. Other replies cannot confirm recovery. Restart the proxy and check a fresh request."
            }
            if summary.tcpRecoveryUnknown {
                return "This core cannot confirm the outcome. Restart the proxy and check for a fresh reply."
            }
        }
        if let earlier = item.lastLocalReply {
            let next = client.phase == .running
                ? "Check a new request in your app." : "Start the proxy and check a new request in your app."
            return "Earlier local reply · \(earlier.formatted()). \(next)"
        }
        return client.phase == .running
            ? "Send a request in your app. Look for a new reply before keeping this revision."
            : "Start this revision and look for a reply in your app before keeping it."
    }

    var body: some View {
        let title = Label(client.revisionStatus ?? item.revisionLabel,
            systemImage: "clock.badge.questionmark").font(.headline)
        let actions = HStack {
            Button("All Revisions") { client.showVersions = true }
            Button("Make Preferred…") { confirming = true }
                .disabled(!client.canPrefer)
        }
        VStack(alignment: .leading, spacing: 7) {
            ViewThatFits(in: .horizontal) {
                HStack {
                    title
                    Spacer()
                    actions
                }.fixedSize()
                VStack(alignment: .leading, spacing: 7) {
                    title
                    actions
                }
            }
            if let other = client.savedAlternative {
                Text(other).font(.callout).fixedSize(horizontal: false, vertical: true)
            }
            if let guidance {
                Text(guidance)
                    .font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            }
        }
        .confirmationDialog(
            "Use this revision as your preferred copy?", isPresented: $confirming, titleVisibility: .visible
        ) {
            Button("I Checked My App · Make Preferred") { client.keepUpdate() }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("Confirm your app worked with this revision. Earlier copies stay in history.")
        }
    }
}

struct DetailRow: View {
    let name: String
    let value: String

    init(_ name: String, value: String) {
        self.name = name
        self.value = value
    }

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 14) {
            Text(name).foregroundStyle(.secondary)
            Spacer(minLength: 0)
            Text(value).multilineTextAlignment(.trailing).textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
        }.accessibilityElement(children: .ignore)
            .accessibilityLabel(name).accessibilityValue(value)
    }
}

struct ProfileSummary: View {
    let preview: Preview
    var compact = false

    var body: some View {
        GroupBox {
            VStack(alignment: .leading, spacing: 10) {
                DetailRow("Connection address", value: preview.identity.address)
                DetailRow("Certificate name", value: preview.identity.name)
                DetailRow(
                    "Server trust", value: preview.trust.roots.label + (preview.trust.outerPin ? " + pin" : "")
                )
                DetailRow("Route", value: preview.policy.intermediary.title)
                if let origin = preview.identity.origin {
                    DetailRow("Origin certificate name", value: origin)
                    DetailRow(
                        "Origin trust",
                        value: (preview.trust.originCa ? "Supplied CA only" : "Built-in WebPKI roots")
                            + " + pin")
                }
                if preview.identity.serverPin != nil || preview.identity.originPin != nil {
                    DisclosureGroup("Compare certificate pins") {
                        PinDetails(identity: preview.identity)
                    }
                }
                if preview.policy.intermediary == .terminating {
                    Label(
                        "Only continue if you trust the intermediary with the tunnel contents.",
                        systemImage: "exclamationmark.triangle"
                    )
                    .font(.callout).fixedSize(horizontal: false, vertical: true)
                }
                if compact {
                    DisclosureGroup("More profile settings") { settings }
                } else {
                    Divider()
                    settings
                }
            }.padding(10).accessibilityElement(children: .contain)
        }
    }

    @ViewBuilder private var settings: some View {
        DetailRow("TCP preference", value: preview.policy.tcpPreference.title)
        DetailRow("Allowed UDP", value: preview.policy.udpAllowed.title)
        DetailRow("Key exchange", value: preview.exchange)
        DetailRow("Channel binding", value: preview.binding)
        if let schedule = preview.identity.credentialSchedule {
            CredentialReview(schedule: schedule)
        } else {
            DetailRow("Credential schedule", value: "Unavailable from this core")
        }
        let endpoints = preview.identity.listeners
        DetailRow("Configured SOCKS5", value: Listeners.setting(endpoints.socks))
        DetailRow("HTTP CONNECT", value: Listeners.setting(endpoints.http))
        DetailRow("Local DNS relay", value: Listeners.setting(endpoints.dns))
        Text("These are offline settings. Only a connection can verify the server.")
            .font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
    }
}

struct SessionEvidence: View {
    let summary: SessionSummary
    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            if summary.stale {
                Label(
                    "Status reads are overdue. Refresh or restart the proxy.",
                    systemImage: "clock.badge.exclamationmark"
                )
                .foregroundStyle(.orange)
            } else if let problem = summary.currentLocalIssue {
                Label(problem.title, systemImage: "exclamationmark.triangle").foregroundStyle(.orange)
                Text(problem.help).font(.callout).fixedSize(horizontal: false, vertical: true)
            } else if summary.report.tcp.requests == 0 && summary.report.udp.received == 0
                && summary.report.activity.tcpRequested == nil
            {
                if summary.report.activity.localAccepted != nil {
                    Text("A local app connected without a destination request. Check its proxy type and port in Use in an App.")
                } else if summary.report.local.dnsRequests > 0 {
                    Text("Only DNS requests observed. Choose Use in an App and open a new connection in your app.")
                }
            }
            if summary.waitingForFirstApp {
                Label("Waiting for your first request", systemImage: "arrow.up.right.square")
                    .font(.headline)
                Text("Choose Use in an App to check the proxy address and port. Then open a new connection in that app.")
                    .font(.callout).fixedSize(horizontal: false, vertical: true)
                if summary.report.configured.udpAllowed == .none { flow("UDP", summary.udp) }
            } else {
                flow("TCP", summary.tcp)
                flow("UDP", summary.udp)
            }
            if !summary.stale, summary.report.udp.queueFull > 0 {
                Label("UDP queue drops this run · \(summary.report.udp.queueFull). See Activity for details.",
                    systemImage: "exclamationmark.triangle")
                    .font(.callout).foregroundStyle(.orange).fixedSize(horizontal: false, vertical: true)
            }
            if let label = summary.failureLabel,
                !summary.tcp.warning, !summary.udp.warning, summary.currentLocalIssue == nil
            {
                Text("\(label). See Activity for details.")
                    .font(.callout).foregroundStyle(.secondary)
            }
            Text("Last status read · \(summary.read.formatted(date: .omitted, time: .standard))")
                .font(.caption).foregroundStyle(.secondary).monospacedDigit()
        }
    }

    private func flow(_ label: String, _ flow: SessionSummary.Flow) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            HStack {
                Text(label).fontWeight(.medium)
                Spacer()
                Text(flow.text).foregroundStyle(flow.warning ? Color.orange : Color.primary)
                    .multilineTextAlignment(.trailing)
            }
            if let detail = flow.detail {
                Text(detail).font(.callout).foregroundStyle(.secondary)
            }
        }.fixedSize(horizontal: false, vertical: true).accessibilityElement(children: .combine)
    }
}

struct PrivacyInfo: View {
    let policy: Policy?
    var body: some View {
        paragraph(
            "scope", "Local access",
            "Choose a proxy inside each app. Local ports do not check app identity or require a login. Use them on a trusted Mac. System routing stays unchanged."
        )
        paragraph(
            "globe", "Name lookups",
            "Ask your app to forward names through SOCKS5. Local lookups can leave the proxy path. Maverick cannot verify an app’s DNS choices."
        )
        paragraph(
            "eye", "What others can see",
            "The server sees destinations and plaintext content. Use HTTPS. Observers can see timing and volume."
        )
        if let policy, policy.intermediary != .none {
            paragraph(
                "network", "Intermediary",
                policy.intermediary == .protected
                    ? "Inner TLS is required. Timing, volume and the origin name can remain visible."
                    : "The intermediary can read the tunnel contents. Confirm you trust it before starting.")
        }
        paragraph(
            "folder", "Private files",
            "Saved profiles include plaintext credentials in owner-only files. One-time sessions do not save a profile or change your originals. Only share the prepared summary for troubleshooting."
        )
    }

    private func paragraph(_ symbol: String, _ title: String, _ detail: String) -> some View {
        HStack(alignment: .top, spacing: 14) {
            Image(systemName: symbol).font(.title3).foregroundStyle(.secondary).frame(width: 22)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 4) {
                Text(title).font(.headline)
                Text(detail).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            }
        }
    }
}

/// Display local review facts only, without a credential identifier or secret.
private struct CredentialReview: View {
    let schedule: CheckResult.CredentialSchedule

    private func localTime(_ value: Int64) -> String {
        Date(timeIntervalSince1970: Double(value)).formatted(
            .dateTime.year().month().day().hour().minute().second().timeZone(.specificName(.long)))
    }

    var body: some View {
        if let at = schedule.nextAt {
            DetailRow("Next credential", value: "Included")
            DetailRow("Automatic switch", value: schedule.automatic ? "On" : "Off")
            DetailRow("Eligible from", value: localTime(at))
            DetailRow("At review", value: schedule.checkedAt < at ? "Before activation" : "Activation time reached")
            DetailRow("New authentication", value: schedule.usingNext ? "Next credential" : "Original credential")
            Text("Local estimate at \(localTime(schedule.checkedAt)). Recheck after a clock or schedule change. An open connection may use a different credential. Only the server can confirm access.")
                .font(.callout).foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
        } else {
            DetailRow("Next credential", value: schedule.nextReferenced ? "Referenced only, unavailable" : "None included")
        }
    }
}
