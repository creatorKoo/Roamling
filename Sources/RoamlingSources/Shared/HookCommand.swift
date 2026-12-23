// SPDX-FileCopyrightText: 2026 GooBeom Jeoung
// SPDX-License-Identifier: GPL-3.0-only

import Foundation

/// How an agent's hook reaches Roamling.
///
/// The string here is written into the user's own config, so it has to be a
/// command their shell will run -- which makes it the one place in this module
/// where the host operating system shows through. Both installers share it so
/// the two configs cannot drift.
public enum HookCommand {
    /// Windows has shipped `curl.exe` in System32 since 10 build 1803, and it
    /// is the real curl rather than an alias, so only the path differs.
    public static var curlPath: String {
        #if os(Windows)
        "curl.exe"
        #else
        "/usr/bin/curl"
        #endif
    }

    /// On Windows, native curl opens the null device itself. Shell redirection
    /// to NUL creates a file in Git Bash; /dev/null is not a PowerShell sink.
    /// Both swallow curl's failure exit status: a closed companion must not
    /// surface as a failed hook. Windows PowerShell cannot parse `|| true`.
    private static var silencer: String {
        #if os(Windows)
        "--fail-early --output NUL ; exit 0"
        #else
        ">/dev/null 2>&1 || true"
        #endif
    }

    /// Windows uses double quotes for native curl's arguments.
    private static func quoted(_ value: String) -> String {
        #if os(Windows)
        "\"\(value)\""
        #else
        "'\(value)'"
        #endif
    }

    /// Forwards the hook's stdin, unread, to the authenticated loopback
    /// receiver. Nothing about the payload is inspected on the way.
    public static func forwardStandardInput(
        to endpoint: URL,
        tokenHeader: String,
        token: String,
        marker: String
    ) -> String {
        // PowerShell parses an unquoted @- as syntax rather than an argument.
        #if os(Windows)
        let standardInput = quoted("@-")
        #else
        let standardInput = "@-"
        #endif
        return "\(curlPath) --silent --connect-timeout 0.15 --max-time 0.3 "
            + "--request POST --header \(quoted("Content-Type: application/json")) "
            + "--header \(quoted("\(tokenHeader): \(token)")) --data-binary \(standardInput) "
            + "\(quoted(endpoint.absoluteString)) \(silencer) # \(marker)"
    }
}
