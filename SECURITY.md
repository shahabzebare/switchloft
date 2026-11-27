# Security policy

## Reporting a vulnerability

Please **don't open a public issue** for a security problem. Report it privately through GitHub instead:

1. Go to the repository's **Security** tab.
2. Choose **Report a vulnerability** (or open <https://github.com/shahabzebare/switchloft/security/advisories/new>).
3. Include:
   - what the problem is and what an attacker could do with it;
   - the steps to reproduce, or a proof of concept;
   - the Switchloft version and OS, and the WAHA version and engine if relevant;
   - any logs, with API keys and message content removed.

You'll get an answer within a week. Fixes are released as soon as they are ready, and you'll be credited in the release notes unless you'd rather not be.

## Scope

In scope is the Switchloft desktop app, in particular:

- **API key handling:** storage in the OS keychain, and keeping keys out of logs, URLs, the database and the Flutter side (plan §8);
- **local data:** the message database, the media cache and log files;
- **the passkey bridge page:** the local loopback server used for passkey pairing;
- **media URL rules:** when the app sends an API key with a media request, and to which hosts;
- **TLS and SSH options:** custom CAs, certificate pinning and the SSH tunnel;
- **the update mechanism and release artifacts.**

Out of scope: bugs in WAHA itself. Report those to [devlike.pro](https://waha.devlike.pro/) through the WAHA project. Account restrictions by WhatsApp are not security vulnerabilities in Switchloft.

## Supported versions

Switchloft is pre-release. Only the latest release, and the `main` branch, get security fixes.
