# Sourced by the tests that run inside a machine of their own: how they check, and a github.com that
# holds the archive in /packed as a release, signed with a key made for the test.
failed=0
check() { # <what> <command...>
    local what=$1 said
    shift
    if said=$("$@" 2>&1); then echo "PASS  $what"; else echo "FAIL  $what -- ${said: -400}"; failed=1; fi
}
refused() { ! "$@"; }
within() { # <seconds> <command...>
    local end=$((SECONDS + $1))
    shift
    until "$@"; do [ $SECONDS -lt $end ] || return 1; sleep 0.3; done
}

[ -f /packed/hypermesh-*-linux-musl.tar.gz ] || { echo "there is no archive to try" >&2; exit 2; }
archive=$(basename /packed/hypermesh-*-linux-musl.tar.gz)
target=$(uname -m)-unknown-linux-musl
version=${archive#hypermesh-}
version=${version%-"$target".tar.gz}

# What GitHub would answer
releases=/web/hypermesh-online/hypermesh/releases/download/$version
api=/web/repos/hypermesh-online/hypermesh
mkdir -p "$releases" "$api"
cp "/packed/$archive" "$releases/"
mkdir /web/program && tar xzf "/packed/$archive" -C /web/program --strip-components 1
signer() { # <name> <command...>, as scripts/release/sign.sh has it
    HYPERMESH_SOCK=/web/$1/ctl.sock /web/program/hypermesh --json --data-dir "/web/$1" "${@:2}"
}
sign() { # <name>
    (cd "$releases" && sha256sum -- *.tar.gz > SHA256SUMS && signer "$1" trustchain sign SHA256SUMS) >/dev/null
}
for name in ours another; do mkdir -m 700 "/web/$name" && signer "$name" status >/dev/null; done
printf '[{"url": "x", "tag_name": "%s", "prerelease": true}]' "$version" > "$api/releases?per_page=1"
certificate() { # <file without ending> <names>
    openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 2 -subj "/CN=test" \
        -addext "subjectAltName=$2" -addext "basicConstraints=critical,CA:FALSE" -keyout "$1.key" -out "$1.pem" 2>/dev/null
}
certificate /web/github "DNS:github.com,DNS:api.github.com"
export CURL_HOME=/web
cat > /web/.curlrc <<'CURL'
cacert = "/web/github.pem"
connect-to = "github.com:443:127.0.0.1:4443"
connect-to = "api.github.com:443:127.0.0.1:4443"
CURL
mkdir -p /etc/systemd/system/hypermesh-update.service.d
printf '[Service]\nEnvironment=CURL_HOME=/web\n' > /etc/systemd/system/hypermesh-update.service.d/test.conf
(cd /web && exec openssl s_server -quiet -accept 4443 -cert github.pem -key github.key -WWW) >/dev/null 2>&1 &
within 10 curl -s -o /dev/null "https://api.github.com/repos/hypermesh-online/hypermesh/releases?per_page=1"
within 30 systemctl is-system-running --quiet

# The script as it is, but for whose signature it trusts
echo first > /web/first
our_node=$(signer ours trustchain sign /web/first | grep -oE '[0-9a-f]{64}')
ours=$(/web/program/hypermesh --json trustchain verify /web/first --by "$our_node" | sed -n 's/.*"root_key": "\(.*\)\\n".*/\1/p')
sed -z "s|\nSIGNER=\"[^\"]*\"|\nSIGNER=\"$ours\"|; s|\nSIGNER_NODE=\"[^\"]*\"|\nSIGNER_NODE=\"$our_node\"|" \
    /scripts/install.sh > /web/install.sh
# It is in the archive too: an installed one makes the updates.
mv /web/program "/web/hypermesh-$version-$target"
ln -s "hypermesh-$version-$target" /web/program
install -m 755 /web/install.sh /web/program/install.sh
pack() { tar -C /web -czf "$releases/hypermesh-$1-$target.tar.gz" "hypermesh-$1-$target"; }
pack "$version"
next_release() { # <version> <signer> <program in place of the node, or none>
    releases=/web/hypermesh-online/hypermesh/releases/download/$1
    mkdir -p "$releases" && cp -r /web/program/ "/web/hypermesh-$1-$target"
    if [ -n "${3:-}" ]; then printf '%s\n' "$3" > "/web/hypermesh-$1-$target/hypermesh"; else echo >> "/web/hypermesh-$1-$target/hypermesh"; fi
    pack "$1" && sign "$2"
    printf '[{"url": "x", "tag_name": "%s", "prerelease": true}]' "$1" > "$api/releases?per_page=1"
}
