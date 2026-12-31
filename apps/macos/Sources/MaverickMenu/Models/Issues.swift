import Foundation

enum LocalIssue: String, Error, Sendable, LocalizedError {
    case config, credential, unsupported, endpoint, timeout, permission, save, conflict, preservation
    case addressInUse = "address_in_use"
    case localIO = "local_io"
    case listenerOverlap = "listener_overlap"
    case listenerScope = "listener_scope"
    case outerCA = "outer_ca"
    case originCA = "origin_ca"
    case loopbackH2 = "loopback_h2"
    case loopbackH3 = "loopback_h3"
    case loopbackAuto = "loopback_auto"
    case unavailable, incompatible, interrupted, missing, invalidName, duplicateName
    case manageWhileRunning, link, portable, report, library, noQR, input, comparison, pair
    case serverCAMissing = "server_ca_missing"
    case serverCAMismatch = "server_ca_mismatch"
    case originCAMissing = "origin_ca_missing"
    case originCAMismatch = "origin_ca_mismatch"
    case session, unchangedPorts, onceBusy, onceFailed
    case invalidPort, reviewChanged
    case confirmation, libraryChanged, missingIndex, missingClient, recoveryChanged, matchChanged

    var errorDescription: String? { help }

    var help: String {
        switch self {
        case .config: "Choose a valid client file. Ask the operator to check its format and supported features."
        case .credential:
            "Ask the operator for a complete private profile with its current credential and any scheduled replacement."
        case .unsupported:
            "This configuration needs features the bundled client cannot run. Choose an explicit proxy profile."
        case .endpoint: "The server address, port or certificate name is invalid. Request a corrected profile."
        case .permission: "Check local access. In Finder, use Get Info to confirm only you can read the private file."
        case .save: "The private copy could not be saved. Check free space and folder permissions."
        case .conflict: "An entry already exists. Choose a different destination."
        case .preservation: "The client could not preserve all settings in a local copy. Request a new profile."
        case .addressInUse:
            "A local port is busy. Stop the other client or try temporary ports for this session."
        case .localIO: "Check access to the profile and its files. If startup still fails, run Local Check."
        case .input: "The file is missing, inaccessible or unsuitable. Choose a readable local file."
        case .listenerOverlap: "SOCKS and HTTP need different local TCP ports. Ask for a corrected client."
        case .listenerScope: "Choose a profile that listens only on this Mac."
        case .outerCA:
            "The server CA is missing or invalid. Keep the matching public PEM file with the profile."
        case .originCA: "The origin CA is missing or invalid. Request the matching public PEM file."
        case .loopbackH2, .loopbackH3, .loopbackAuto:
            "Local practice failed. Check local loopback access and temporary storage. No remote service was tested."
        case .timeout: "The local program did not respond in time. Try local practice before starting again."
        case .incompatible: "The bundled core and app do not match. Use a complete, checked app bundle."
        case .missing: "The bundled core is missing. Use a complete app bundle."
        case .unavailable: "Could not run the local program. Check the app bundle and try local practice."
        case .interrupted: "The local client exited unexpectedly. Restart it and check for a new reply."
        case .invalidName: "Choose a name between 1 and 60 characters."
        case .duplicateName: "That name is in use. Give this revision another name to keep both copies."
        case .manageWhileRunning: "Stop the current client before switching profiles."
        case .link: "Choose a portable v2 link. It must come from the same export as the credential file."
        case .comparison:
            "Cannot read the earlier profile or one of its CA files. Check the original before updating."
        case .pair:
            "Choose the private credential from this exact export. A file from another QR or link won’t work."
        case .serverCAMissing: "Choose the public server CA from this export."
        case .serverCAMismatch: "The server CA does not match. Check the original file and remove any extra CA."
        case .originCAMissing: "Choose the public origin CA for the protected connection."
        case .originCAMismatch: "The origin CA does not match this export. Ask for the correct public file."
        case .onceBusy: "Session ended because a port is busy. Review the original again and choose automatic ports."
        case .onceFailed:
            "The temporary session failed or was interrupted. No profile saved. Review the original to retry."
        case .session: "Private transfer failed. Use a matching core and a profile of at most 1 MiB after review."
        case .unchangedPorts: "These ports are already configured. Use the current profile or change a port."
        case .invalidPort: "Use a port from 1 to 65535, or 0 for an automatic port."
        case .confirmation: "Review and confirm this revision before continuing."
        case .portable:
            "Check that the link, private credential and any public CA files came from the same export."
        case .report: "Choose a new report filename in a writable folder."
        case .library: "Check access to the profile folder and its index. In Manage Profiles, choose Check Again."
        case .missingIndex: "The profile index is missing. Open Manage Profiles and choose Check Again."
        case .missingClient:
            "The private client file is missing or unreadable. Restore the complete profile folder or import an authorized handoff. The index alone cannot restore access."
        case .recoveryChanged:
            "The profile or its certificates changed. Review the copy again before registering it."
        case .reviewChanged:
            "The checked profile or its certificates changed. The proxy stayed stopped."
        case .matchChanged:
            "The saved files no longer match the handoff. Choose Back and review the files again."
        case .libraryChanged: "The profile list changed. Stop the proxy if needed, then choose Reload Profiles or Check Again in Manage Profiles."
        case .noQR: "Choose an image containing one clear Maverick QR code, or use a link file."
        }
    }
}

enum OpenIssue: String, Codable, Sendable {
    case config, closed, network, tls, handshake
    case protocolError = "protocol"
    case unsupported, other
    case localCapacity = "local_capacity"
    case remoteCapacity = "remote_capacity"
    case proxyTimeout = "proxy_timeout"
    case handshakeTimeout = "handshake_timeout"
    case targetTimeout = "target_timeout"
    case targetConnect = "target_connect"

    var help: String {
        switch self {
        case .network:
            "The connection failed. Check your network and the connection address. If it persists, ask the operator to check the server."
        case .proxyTimeout:
            "Timed out waiting for a proxy connection. It may be busy or unreachable. Try a new request, then check server access with the operator."
        case .tls:
            "Secure setup failed. Check your Mac’s clock. Confirm the certificate name, issuer, pins and expiry with the operator. Ask about server connection limits too."
        case .handshake:
            "The proxy handshake failed. Ask the operator to check access and protocol compatibility."
        case .handshakeTimeout:
            "The proxy handshake timed out. A busy connection can delay setup. Try a new request, then ask the operator to check capacity and compatibility."
        case .targetConnect:
            "The proxy could not open this destination. Other requests can continue. Check the address and ask the operator about server policy."
        case .targetTimeout:
            "The proxy connected but did not confirm the destination in time. Try a new request. If it persists, ask the operator to check the destination."
        case .localCapacity:
            "This Mac reached its connection limit. Close unused sessions here, then try a new request."
        case .remoteCapacity:
            "The server reported a connection limit. Existing sessions can continue. Try later or ask the operator to check your limit."
        case .config: "Review the local profile. Ask the operator to check its settings."
        case .unsupported: "This route needs an unavailable feature. Ask the operator for a compatible profile."
        case .protocolError: "The exchange failed. Confirm both versions with the operator."
        case .closed: "The app’s connection closed during setup. Retry the request in that app."
        case .other: "The request failed. Try local practice and review the profile."
        }
    }
}
