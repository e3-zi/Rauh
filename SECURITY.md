# Security Policy

- Do **not** open public issues for exploitable vulnerabilities.
- Rauh executes privileged system package managers only via Polkit (`pkexec`) and strict argument arrays (never shell strings).
- AUR packages, AppImages, and third-party web catalogs are treated as untrusted sources.
- Never run Rauh as root.
