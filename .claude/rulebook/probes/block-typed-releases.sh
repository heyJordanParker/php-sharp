#!/usr/bin/env bash
# rulebook-expect sharp/block-typed-releases
gh workflow run release.yml --ref master -f run=1
# rulebook-expect sharp/block-typed-releases
gh api --method POST 'repos/{owner}/{repo}/actions/workflows/release.yml/dispatches' -f ref=master
sharp/bin/release 1
gh workflow run base-images.yml --ref image/abc
