#!/usr/bin/env bash
# Does a file, tracked or new, say whose computer it comes from, or how to reach a machine of ours? Everything
# here is public. Home folders of nobody in particular are fine: person, user, you, runner.
set -uo pipefail
cd "$(dirname "$0")/.." || exit 2

found=0
look() { # <what it is> <extended regular expression> <what is fine>
    if git grep --untracked -anoE "$2" -- ':!scripts/check-traces.sh' | grep -vE "$3"; then
        echo "^ $1" >&2
        found=1
    fi
}
look "somebody's home folder" '/(home|Users)/[a-zA-Z0-9_-]+(/|$)' '/(home|Users)/(person|user|you|runner)(/|$)'
look "a project of Google Cloud" 'project-[0-9a-f]{8}-[0-9a-f]{4}' '^$'
look "a login on a machine" '[a-z][a-z0-9_-]*@(([0-9]{1,3}\.){3}[0-9]{1,3}|trust\.hypermesh\.online)' '@127\.'
exit $found
