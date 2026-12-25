# Security policy

## Report a vulnerability privately

Use **Security → Report a vulnerability** in the upstream GitHub repository. Keep exploit details out of public issues, discussions and pull requests.

Include the affected release or commit, installation method, model and firmware if relevant, the access needed to reproduce the issue, observed behavior and impact. Use a minimal example with dummy data. Remove credentials, tokens, serial numbers, personal network addresses and reading history from attachments.

If a real credential has already been shared, revoke or rotate it immediately. Removing a public post or commit can leave copies elsewhere.

## Protect a running Kindle

The daemon can capture the screen, send input and read selected logs. The default network listener accepts connections on port 6789. Enable authentication and restrict access to trusted devices. HTTP traffic is unencrypted. For remote use, bind the daemon to `127.0.0.1:6789` and use an SSH tunnel. Stop the daemon when finished.
