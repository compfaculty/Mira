# HTTPS and user authentication

Target scope for M2. Select and review maintained TLS, ACME, password hashing, TOTP and QR libraries during implementation planning.

## HTTPS

- Ship direct HTTPS with an operator-supplied certificate chain and private key. Validate the pair before serving application traffic. An invalid certificate configuration must fail closed. An explicit loopback-only HTTP mode supports local development.
- Offer opt-in automatic issuance and renewal via Let's Encrypt for a documented single-host deployment. The initial ACME profile uses HTTP-01 with a public hostname and reachable port 80. Before a certificate is available, the HTTP listener serves only the challenge path. Once HTTPS is ready, redirect other HTTP requests to the configured HTTPS origin. [Let's Encrypt challenge types](https://letsencrypt.org/docs/challenge-types/)
- Persist ACME account keys and certificate material in restricted storage across restarts. Renew with bounded retry and backoff, and activate each verified replacement without restarting the app. Report renewal failures and approaching expiry without exposing key material. Keep serving a still-valid certificate during transient renewal failures. If it expires, fail closed while renewal continues.
- Support deployments that terminate TLS at a reverse proxy. Trust forwarded scheme and host information only from explicitly configured proxies and use a configured public origin for redirects. Production session cookies remain `Secure` in either TLS mode.

Verify supplied-certificate, ACME and reverse-proxy deployments end to end using synthetic certificates and a disposable ACME service. Cover cold start, certificate reuse after restart, live renewal, renewal failure and expiry, invalid key pairs, redirects and spoofed forwarding headers. Verify the public issuance path against [Let's Encrypt staging](https://letsencrypt.org/docs/staging-environment/) before enabling the production endpoint.

The supplied-certificate profile checks the PEM files, chain to a configured trust root, validity at startup, server name, and key consistency before binding. It serves HTTP/1.1 over TLS. It limits simultaneous connections to 256, TLS negotiation to 5 seconds, header reads to 10 seconds, and HTTP connections to 120 seconds after negotiation. Certificate replacement requires a process restart. Startup verification leaves revocation checking and later certificate expiry enforcement to clients. [Operator setup](../../README.md#serve-https-with-your-certificates)

The opt-in ACME profile targets Let's Encrypt staging on Unix. It uses HTTP-01 for one hostname, keeps the ACME account and certificate/key records in a private state directory, and renews after two-thirds of the certificate lifetime. Failed attempts back off from 30 seconds up to 15 minutes. Only a verified, persisted replacement takes over. The earlier of the chain's expiry times bounds active TLS handshakes and connections. After expiry the app continues challenge serving and renewal attempts. [Operator setup](../../README.md#try-automatic-certificates-with-lets-encrypt-staging)

The reverse-proxy profile admits HTTPS only when the immediate TCP peer is on the explicit IP allowlist and sends a single matching `X-Forwarded-Proto` and `X-Forwarded-Host`. The router sees the configured public scheme and authority through its URI and Host. Mira removes forwarding headers before routing. Redirects use the configured HTTPS origin and preserve the request path and query. Configure the edge to replace client-supplied forwarding values and limit backend access to the trusted peers. [Operator setup](../../README.md#serve-behind-a-reverse-proxy) · [Forwarded header integrity](https://www.rfc-editor.org/rfc/rfc7239.html#section-8.1)

## User authentication

- Ship reusable sign-in and sign-out flows with secure password hashing, session expiry and revocation, CSRF protection and session ID rotation on completed login.
- Let users enroll after recent password verification. Render the QR code locally in a non-cacheable response, offer a manual setup key, and activate enrollment only after the user enters a valid code from their authenticator app. Use [RFC 6238 TOTP](https://www.rfc-editor.org/info/rfc6238/) with a maintained library. Treat QR contents and setup keys as credentials and keep them out of logs, telemetry and admin views.
- Allow application policy to require TOTP and require it for admin access by default. After password verification, use a short-lived pending session restricted to second-factor verification or required initial enrollment. A pending session grants neither application access nor administrator privileges.
- Encrypt TOTP secrets at rest with a separately managed key. Limit login and verification attempts, bound clock tolerance, and atomically record the last accepted time step to prevent replay across concurrent requests and restarts.
- Issue single-use recovery codes, display them once, and store only their hashes. Redeem a code atomically after password verification. Require recent password and second-factor verification or the documented recovery flow for factor reset. Revoke existing sessions and unused recovery codes when a factor is reset. Audit enrollment, reset and recovery without recording secret material.

Verify first-admin setup, login, logout, account recovery and factor replacement in the scaffold. Test invalid and expired codes, concurrent reuse, enrollment bypass, unauthorized factor changes, rate limits, and invalidated sessions and recovery codes.
