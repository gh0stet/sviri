#!/usr/bin/env bash
# Says which jobs of the "App" workflow a change needs. Reads the names of the changed files, one
# per line, and prints `job=true` or `job=false` for each job. What it does not know needs all of
# them, except for the installer test, which only covers the installer and updates.
set -euo pipefail

windows=false android=false linux=false installer=false
while IFS= read -r file; do
    case $file in
        CHANGELOG.md) linux=true ;;
        # An update has to bring the library along.
        core/src/db.rs) windows=true android=true linux=true installer=true ;;
        docs/* | *.md) ;;
        app/android/*) android=true ;;
        app/linux/*) linux=true ;;
        installer/* | update/* | app/tool/* | app/windows/* | app/lib/src/desktop/updat*)
            windows=true linux=true installer=true ;;
        .github/workflows/player.yml) ;;
        .github/*) windows=true android=true linux=true installer=true ;;
        app/lib/src/desktop/* | app/integration_test/* | firewall/*) windows=true linux=true ;;
        *) windows=true android=true linux=true ;;
    esac
done
printf '%s\n' "windows=$windows" "android=$android" "linux=$linux" "installer=$installer"
