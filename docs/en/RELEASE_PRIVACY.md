# Release verification and privacy protection

[繁體中文](../RELEASE_PRIVACY.md) · **English** · [Documentation index](README.md)

## Commits and ordinary CI

- Use your verified GitHub noreply commit address and a public display name. Provide deployment credentials through CI secrets or environment variables; never put their values in Git, documentation, examples or artifacts.
- Use repository-relative links instead of local absolute paths. Ordinary CI checks current source; enable `STRICT_GIT_PRIVACY` to validate new commit identities.
- Run `python3 scripts/privacy-scan.py --source HEAD` to check the current commit. Use `--history` for all reachable locally fetched refs. This scans recognized patterns, not a guarantee of absence of personal information. Supply paths separately to scan uncommitted files. Output is categorized and counted, not the matched values.

## iOS SwiftPM candidate

1. Run the separate macOS workflow on a controlled release branch or with a manual trigger for Metal regression tests and CI packaging. Obtain the candidate ZIP and checksum after its privacy scan passes.
2. The version tag, download URL and SHA-256 in `Package.swift` must correspond to the same tested artifact. Do not use unverified local binaries or overwrite an existing checksum-pinned release.
3. The final tag workflow must pass source, history, cross-platform tests, package privacy checks and the shared manifest gate. If a candidate ZIP selected for preservation differs internally from the fresh CI artifact, or if the checksum does not match, stop and revalidate; never bypass checks to turn CI green.
4. Publishing to different package registries is not an atomic transaction. Every publisher depends on the shared prepublication gate and rechecks the manifest. If a downstream publication fails, retry the specific channel with verified artifacts rather than overwriting an existing version.

## Privacy incident in history or releases

Revoke confirmed exposed credentials first (if any) and isolate affected data. Start with a read-only audit and an isolated history rewrite rehearsal. Rewriting public branches/tags, removing shipped files, or contacting external support requires separate authorization. GitHub caches, read-only pull-request refs, forks and third-party clones cannot be removed by a new commit. Even after passing local checks, independently recheck public refs and all artifacts.

See [GitHub's sensitive-data removal guidance](https://docs.github.com/en/authentication/keeping-your-account-and-data-secure/removing-sensitive-data-from-a-repository).
