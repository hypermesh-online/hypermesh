#!/bin/bash
# Sync crate status to website data
# Reads crate-status.toml files, generates TypeScript output and updates the counts quoted in the documents
set -e
cd "$(dirname "$0")/.."
node --experimental-strip-types scripts/sync-status.ts "$@"
python3 scripts/quote-status.py
