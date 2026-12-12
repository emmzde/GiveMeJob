# Security policy

## Supported versions

Security fixes target the latest release and the default branch. This is a pet
project; older binaries do not receive backports.

## Reporting a vulnerability

Please do not open a public issue for a suspected vulnerability or exposed
credential. Use GitHub's private security advisory form for this repository, or
contact the repository owner privately through their GitHub profile. Include a
minimal reproduction, affected version and impact, but never include a real API
key or personal job-search data.

## Credential model

- User-provided AI credentials are stored in Windows Credential Manager.
- The public app must never embed demo, provider, updater or signing secrets.
  Local backups, JSON and CSV can contain personal text; protect them as
  sensitive files. Windows Credential Manager is separate from backup data.
- The application checks release metadata only; no automatic installer runs.
  An updater signature is not a Windows Authenticode signature.
- Pull-request workflows do not receive release environment secrets.
- `.env`, private keys, databases and generated catalog archives are ignored by
  Git and must remain untracked.

Releases include `SHA256SUMS.txt`. Installers are not yet
code-signed. Compare to a trusted copy of the manifest: files and hashes from
the same compromised source cannot establish publisher identity.
