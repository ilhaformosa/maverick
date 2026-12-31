import SwiftUI

struct Dashboard: View {
    @Bindable var client: ClientModel
    @State private var reviewing: Profile?
    @State private var section: Section = .overview
    @State private var columns: NavigationSplitViewVisibility = .automatic
    enum Section: String, CaseIterable {
        case overview = "Overview"
        case activity = "Activity"
        case profile = "Profile"
        case privacy = "Privacy"
    }

    var body: some View {
        NavigationSplitView(columnVisibility: $columns) {
            sidebar.navigationSplitViewColumnWidth(min: 170, ideal: 205, max: 255)
        } detail: {
            if client.catalog.profiles.isEmpty && !client.usingOnce {
                Welcome(client: client)
            } else {
                detail
            }
        }
        .frame(minWidth: 610, minHeight: 450)
        .onChange(of: client.usingOnce) { _, _ in section = .overview }
        .onChange(of: client.catalog.selectedID) { _, _ in section = .overview }
        .onChange(of: client.phase) { _, state in if state == .starting { section = .overview } }
        .onChange(of: client.showVersions) { _, show in
            if show {
                section = .profile
                client.showVersions = false
            }
        }
        .confirmationDialog(
            "Use this revision?",
            isPresented: Binding(get: { reviewing != nil }, set: { if !$0 { reviewing = nil } }),
            titleVisibility: .visible, presenting: reviewing
        ) { item in
            Button("Recheck and Select") { client.select(item, confirmed: true) }
            Button("Cancel", role: .cancel) {}
        } message: { item in
            Text(item.selectionWarning)
        }
        .onChange(of: client.showActivity, initial: true) { _, show in
            if show {
                section = .activity
                client.showActivity = false
            }
        }
        .toolbar {
            if !client.catalog.profiles.isEmpty || client.usingOnce {
                ToolbarItemGroup {
                    Button {
                        client.practice()
                    } label: {
                        Label("Local Check", systemImage: "stethoscope")
                    }
                    .help("Run a local check while stopped")
                    .disabled(client.busy || client.phase != .stopped)
                    Button {
                        client.saveReport()
                    } label: {
                        Label("Export Summary", systemImage: "square.and.arrow.up")
                    }
                    .help("Save a private summary without names or addresses")
                    .disabled(!client.canExportSummary)
                }
            } else {
                ToolbarItem { AboutMenuButton().help("Show the Menu build and embedded core") }
            }
            ToolbarItem {
                Button {
                    client.beginImport()
                } label: {
                    Label("Import Profile", systemImage: "plus")
                }
                .disabled(!client.canOpenProfileSheet)
                .help("Import a client file or portable link (⌘ I)")
            }
        }
        .sheet(isPresented: $client.importing) {
            client.endImport()
            if !client.catalog.profiles.isEmpty { columns = .all }
        } content: {
            ImportView(client: client)
        }
        .sheet(isPresented: $client.guide) { AppGuide(client: client) }
        .sheet(isPresented: $client.showChecks) { LocalCheck(client: client) }
        .sheet(
            isPresented: $client.showLibrary,
            onDismiss: {
                if !client.catalog.profiles.isEmpty { columns = .all }
            }
        ) { LibraryView(client: client) }
        .onAppear {
            columns = client.catalog.profiles.isEmpty ? .detailOnly : .all
        }
    }

    private var sidebar: some View {
        VStack(alignment: .leading, spacing: 0) {
            List(
                selection: Binding(
                    get: { client.usingOnce ? nil : client.catalog.selectedID },
                    set: { id in
                        guard let id, let profile = client.catalog.profiles.first(where: { $0.id == id }) else {
                            return
                        }
                        if client.catalog.needsReview(profile) {
                            reviewing = profile
                        } else {
                            client.select(profile)
                        }
                    })
            ) {
                SwiftUI.Section("Profiles") {
                    ForEach(client.catalog.sidebar) { profile in
                        Label {
                            VStack(alignment: .leading, spacing: 2) {
                                Text(profile.name).lineLimit(1).truncationMode(.middle)
                                Text(profile.sidebarLabel).font(.caption).foregroundStyle(.secondary)
                            }
                        } icon: {
                            Image(systemName: profile.source == .yaml ? "doc.text" : "link")
                        }
                        .tag(profile.id)
                        .help(profile.name)
                    }
                }
            }
            .listStyle(.sidebar)
            .overlay {
                if client.catalog.sidebar.isEmpty && !client.usingOnce {
                    Text("Manage archived profiles below.").foregroundStyle(.secondary).padding()
                }
            }
            .disabled(!client.canManage)
            .accessibilityLabel("Saved profiles")
            Divider()
            VStack(alignment: .leading, spacing: 10) {
                Button {
                    client.showLibrary = true
                } label: {
                    Label("Manage Profiles…", systemImage: "folder")
                }.buttonStyle(.link).disabled(!client.canOpenProfileSheet)
                    .help("Manage profiles and revisions (⌘ L)")
                if let successful = client.catalog.lastSuccessful, successful.id != client.catalog.selectedID {
                    Button {
                        client.showLibrary = true
                    } label: {
                        Label("Last reply · \(successful.name)", systemImage: "clock.arrow.circlepath")
                            .lineLimit(2)
                    }.buttonStyle(.link).disabled(!client.canManage).help(
                        "Review this revision before using it")
                }
                if client.phase != .stopped {
                    Text("Stop the proxy to switch profiles.").font(.caption).foregroundStyle(.secondary).frame(
                        minWidth: 120, alignment: .leading)
                }
                BuildLabel(core: client.library.core.version)
            }.padding(14)
        }
    }

    private var sectionPicker: some View {
        Picker("View", selection: $section) {
            ForEach(Section.allCases, id: \.self) { section in Text(section.rawValue).tag(section) }
        }
    }

    private var detail: some View {
        let listening = client.phase == .running && !client.statusOverdue
        return VStack(alignment: .leading, spacing: 16) {
            HStack(spacing: 14) {
                ZStack {
                    Circle().fill((listening ? Color.teal : Color.secondary).opacity(0.11))
                    Image(systemName: client.menuIcon).font(.system(size: 25, weight: .medium))
                        .foregroundStyle(listening ? Color.teal : Color.secondary)
                }.frame(width: 52, height: 52).accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 3) {
                    Text(client.usingOnce ? "One-Time Session" : client.catalog.selected?.name ?? "Select a profile")
                        .font(.title2.weight(.semibold))
                        .lineLimit(2).truncationMode(.middle)
                        .help(client.usingOnce ? "One-Time Session" : client.catalog.selected?.name ?? "Select a profile")
                    Text(listening ? "Listening on this Mac" : client.statusTitle)
                        .foregroundStyle(.secondary)
                }
                Spacer()
                if client.busy { ProgressView().controlSize(.small) }
                Button(action: client.toggleProxy) {
                    Label(
                        client.canStop ? "Stop Proxy" : "Start Proxy",
                        systemImage: client.canStop ? "stop.fill" : "play.fill"
                    )
                    .frame(minWidth: 94)
                }.buttonStyle(.borderedProminent).controlSize(.large)
                    .disabled(!client.canStart && !client.canStop)
                    .help("Start or stop the selected profile (⌘ Return)")
            }
            ViewThatFits(in: .horizontal) {
                sectionPicker.pickerStyle(.segmented).labelsHidden().fixedSize()
                sectionPicker.pickerStyle(.menu)
            }
            OnceSwitchNotice(client: client)
            // Have the surrounding controls determine the room left for scrolling.
            // A changing timestamp should not resize the adaptive picker above it.
            Color.clear.overlay(alignment: .topLeading) {
                ScrollView {
                    VStack(alignment: .leading, spacing: 16) {
                        LibraryNotice(client: client)
                        if !client.libraryNeedsReload, let review = client.profileReviewGuidance {
                            VStack(alignment: .leading, spacing: 8) {
                                Label(review, systemImage: "exclamationmark.triangle")
                                    .font(.callout).fixedSize(horizontal: false, vertical: true)
                                if section != .profile && client.phase == .stopped {
                                    Button("Recheck Profile") { client.reviewCurrent() }
                                        .disabled(!client.canManage || !client.canOpenProfileSheet)
                                }
                            }
                        }
                        if !client.importing { MessageBar(client: client) }
                        if client.availableListeners != nil, let notice = client.summary(at: .now)?.transferNotice {
                            Text(notice).font(.callout).fixedSize(horizontal: false, vertical: true)
                        }
                        switch section {
                        case .overview: Overview(client: client)
                        case .activity: ActivityLog(client: client)
                        case .profile: ProfileDetail(client: client)
                        case .privacy: PrivacyInfo(policy: client.preview?.policy)
                        }
                    }.frame(maxWidth: .infinity, alignment: .leading).padding(.bottom, 8)
                        .accessibilityElement(children: .contain)
                }.id(section)
            }
            Divider()
            HStack {
                Text("Closing this window keeps the menu app open. Quit stops the proxy.")
                    .font(.caption).foregroundStyle(.secondary)
                Spacer()
                Menu {
                    Button("Recheck Profile") { client.reviewCurrent() }
                        .disabled(!client.canManage || client.catalog.selected == nil)
                    Button("Deselect Profile") { client.select(nil) }
                        .disabled(!client.canManage || client.catalog.selected == nil)
                    Button("Show Profiles in Finder") {
                        NSWorkspace.shared.open(client.library.root)
                    }
                    Divider()
                    AboutMenuButton()
                    Button("Quit Maverick") { NSApp.terminate(nil) }
                } label: {
                    Label("Options", systemImage: "ellipsis.circle")
                }.fixedSize()
            }
        }
        .padding(.horizontal, 24)
        .padding(.vertical, 18)
    }
}

/// Keep the warning outside the scrolling activity and setup instructions.
struct OnceSwitchNotice: View {
    let client: ClientModel

    var body: some View {
        if client.onceSwitchDue {
            Label(
                "The scheduled switch time has passed. Open connections may still use the earlier credential. To check new access, stop, import the original again and verify a fresh reply.",
                systemImage: "clock.badge.exclamationmark"
            )
            .font(.callout).fixedSize(horizontal: false, vertical: true)
            // The split view probes at zero width. Keep it from measuring
            // a line per character and pushing Stop outside the window.
            .frame(minWidth: 240, alignment: .leading)
        }
    }
}

struct MessageBar: View {
    @Bindable var client: ClientModel
    var body: some View {
        if let text = client.message {
            VStack(alignment: .leading, spacing: 8) {
                HStack(alignment: .top, spacing: 10) {
                    Image(systemName: client.issue == nil ? "info.circle.fill" : "exclamationmark.triangle.fill")
                        .foregroundStyle(client.issue == nil ? Color.accentColor : Color.orange)
                        .accessibilityHidden(true)
                    Text(text).font(.callout).frame(minWidth: 205, maxWidth: .infinity, alignment: .leading)
                        .fixedSize(horizontal: false, vertical: true)
                        .onAppear { if client.issue != nil { AccessibilityNotification.Announcement(text).post() } }
                        .onChange(of: text) { _, value in
                            if client.issue != nil { AccessibilityNotification.Announcement(value).post() }
                        }
                    Button {
                        client.issue = nil
                        client.notice = nil
                    } label: {
                        Label("Dismiss", systemImage: "xmark").labelStyle(.iconOnly)
                    }.buttonStyle(.plain).foregroundStyle(.secondary)
                }
                if client.showingReloadIssue {
                    ReloadProfiles(client: client)
                } else if client.canRetryWithFreePorts {
                    Button("Use Free Ports Once") { client.retryWithFreePorts() }
                        .help("Choose fresh local ports once without changing the saved profile")
                }
            }
            .padding(12)
            .background(.quaternary.opacity(0.5), in: RoundedRectangle(cornerRadius: 10))
        }
    }
}
