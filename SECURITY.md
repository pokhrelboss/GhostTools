# Keeping GhostTools releases safe

## Before sharing code or filing a report

- Keep credentials, private signing keys, authentication cookies, local configuration and personal data off GitHub. This includes commit messages, issue text, logs, screenshots, archives and build output.
- Use sample data in screenshots. Remove real pairing codes, QR codes, addresses, account names and local paths. Check the author and committer email before publishing. GitHub provides a [private commit email](https://docs.github.com/en/account-and-profile/how-tos/email-preferences/setting-your-commit-email-address).
- The public verification key in `ui/update.cjs` lets the app verify updates. Keep the corresponding private key outside source control. Building and testing GhostTools requires no publishing credentials.
- Review staged files with `git diff --cached --stat`. Check the staged changes and outgoing history with [Gitleaks](https://github.com/gitleaks/gitleaks) v8 or later. Do not bypass a warning to push a credential.

```sh
gitleaks git --staged --pre-commit --redact=100
gitleaks git --log-opts="--all" --redact=100
```

## Packaging

Use the [Windows build instructions](docs/build.md). The build script remaps compiler paths and the packaging script checks the executable for local profile paths. Review the files in the package before distributing it. Only ship the application and its listed dependencies, documentation and licenses.

## If you find exposed credentials

Never include the secret itself in a public issue or pull request. Notify the owner privately with the file path and commit ID. Revoke or rotate exposed credentials immediately. Deleting a file from the latest commit leaves earlier copies in history. See [GitHub's guidance on sensitive data](https://docs.github.com/en/authentication/keeping-your-account-and-data-secure/removing-sensitive-data-from-a-repository).
