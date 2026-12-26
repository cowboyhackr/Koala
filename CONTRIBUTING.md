# Contributing

Follow the [build instructions](README.md). Install Gitleaks and configure this checkout before committing.

```sh
git config --local user.email YOUR-GITHUB-NOREPLY-ADDRESS
git config --local core.hooksPath .githooks
```

Use your no-reply address from GitHub email settings. The hook checks commit identities, staged data, whitespace and secrets. Run `python3 scripts/privacy.py` after staging changes. Review the diff yourself. Pattern checks can miss sensitive data.

Use synthetic data and temporary profiles. Include a behavior test for changes to schedules, permissions, migrations, or stored state. Run the tests in the README. For UI changes check both desktop and narrow widths. Run `python3 verify-views.py` after fetching the snapshot dependencies. This requires a local macOS display.

Describe the behavior, test results and any remaining risk in your pull request. Keep unrelated changes separate. Preserve third-party licenses. Follow [the security process](SECURITY.md) for sensitive issues.
