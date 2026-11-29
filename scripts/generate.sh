#!/bin/bash

# Regenerates the wire MODELS under src/generated/models from the PINNED spec.
#
# The generator runs in its official container, so nothing has to be installed
# locally, and it reads the committed spec rather than a URL, so the build is
# reproducible and offline. Refresh the spec with scripts/download-spec.sh, run
# this, and commit both together so a reviewer sees which spec produced which
# client.
#
# MODELS ONLY, deliberately. `-g rust --library reqwest` also emits request
# functions, and two of the semantics this SDK is required to get right are
# unreachable through them: its ResponseContent carries `status` and `content`
# but no HEADERS, so a 429's Retry-After (the only thing separating a retryable
# rate limit from a spent quota) cannot be read, and `download_database` is
# generated as `Result<(), _>`, discarding the 302 whose Location header IS that
# endpoint's answer. Both are pinned by the conformance corpus. Six GET
# operations with no request bodies are ~70 lines of reqwest in transport.rs;
# patching the generated ones on every regeneration would be more code and more
# fragile. The models are kept because they carry the spec's optionality
# exactly, which is the absent-versus-false contract for free.
#
# The output is COMMITTED. crates.io publishes SOURCE and docs.rs compiles it,
# and neither runs a pre-build step, so a gitignored client would ship a crate
# that cannot compile itself.

set -euo pipefail

cd "$(dirname "$0")/.."

GENERATOR_IMAGE="${GENERATOR_IMAGE:-openapitools/openapi-generator-cli:v7.25.0}"

PROPS="packageName=vpndetection,supportAsync=true,hideGenerationTimestamp=true"

# The spec's `Error` schema is the database API's `{rc}` envelope. Left alone it
# generates a model named Error, which is the name this crate's own failure type
# holds, so the two would collide the moment both are re-exported.
NAME_MAP="Error=ErrorEnvelope"

# The four wrapper schemas are inline in the spec, so the generator names them
# after the operation and status code (DatabaseChecksum200ResponseChecksums), and
# one of those is public API here. --model-name-mappings does NOT reach an inline
# schema; only --inline-schema-name-mappings does, keyed by the generator's own
# placeholder name rather than by the Rust name.
NAMES="listDatabases_200_response=DatabaseList"
NAMES="${NAMES},listDownloads_200_response=DownloadList"
NAMES="${NAMES},databaseChecksum_200_response=DatabaseChecksumsResponse"

# EVERY model in the joined spec, not a hand-kept subset. A subset drifts: it
# has to be edited every time the spec grows, and a schema it misses is not a
# build error but a reference to a type nobody generated.
#
# The `format: uuid` fields this pulls in are why `uuid` is a dependency. The
# idiomatic types in src/ still expose those IDs as `String` - a caller passes
# them through - so the crate's public surface does not require the dep.

rm -rf .gen
mkdir -p .gen/spec

# The generator reads a copy of the pinned spec with five of its changes held
# back until a major, so a minor changes no public type: the satellite's `asn`
# stays the i32 it has been, not the i64 that `format: int64` asks for; the
# AS's `country` and `rpki_status` stay Option<String>, as they were while the
# spec left them optional; the AS's `type` (spec 2026.11.26: the free plan does
# not serve it) stays the plain String it has been, required again for the
# generator, and one the wire leaves out reads "" below while a served one that
# is no string still fails the call; the lookup's `is_vpn` (spec 2026.11.28: a
# free key past its day's full answers gets none) stays the plain bool it has
# been, required again for the generator, and one the wire leaves out reads
# false below while a served one that is no boolean still fails the call; and
# the `first_seen` and `last_seen` of the bot, SSH, SMTP, web, DNS resolver and
# BitTorrent details stay strings, as they were before the spec named them
# `format: date`. The pin itself stays the published document. Any edit finding
# nothing to change stops the script, rather than reaching the release
# unnoticed.
SEEN="BotDetail SshDetail SmtpDetail WebDetail DnsResolverDetail BitTorrentDetail"
SEEN="$SEEN" perl -0777 -pe '
    s{(\n    SatelliteDetail:\n(?: {6,}[^\n]*\n)*? {8}asn:\n {10}type: integer\n) {10}format: int64\n}{$1}
        or die "the satellite no longer gives its asn format: int64\n";
    s{(\n    Asn:\n(?: {6,}[^\n]*\n)*? {6}required:\n(?: {8}- \w+\n)*?) {8}- country\n {8}- rpki_status\n}{
        my $list = $1;
        die "the spec requires the AS type again: stop holding it\n" if $list =~ /^ {8}- type$/m;
        $list =~ s/^( {8}- domain\n)/$1        - type\n/m
            or die "the AS requires no domain to hold its type after\n";
        $list;
    }e or die "the AS no longer requires country and rpki_status\n";
    s{(\n    LookupResponse:\n(?: {6,}[^\n]*\n)*? {6}required:\n(?: {8}- \w+\n)*?)( {8}- ip\n)}{
        my ($before, $ip) = ($1, $2);
        die "the spec requires is_vpn again: stop holding it\n" if "$before$ip" =~ /^ {8}- is_vpn$/m;
        "$before$ip        - is_vpn\n";
    }e or die "the lookup answer no longer requires ip\n";
    for my $schema (split " ", $ENV{SEEN}) {
        for my $member (qw(first_seen last_seen)) {
            s{(\n    $schema:\n(?: {6,}[^\n]*\n)*? {8}$member:\n {10}type: string\n) {10}format: date\n}{$1}
                or die "$schema no longer gives its $member format: date\n";
        }
    }
' spec/openapi.yaml >.gen/spec/openapi.yaml

docker run --rm \
    -v "$PWD/.gen/spec:/spec:ro" \
    -v "$PWD/.gen:/out" \
    "$GENERATOR_IMAGE" generate \
    -i /spec/openapi.yaml \
    -g rust --library reqwest \
    -o /out \
    --global-property "models,supportingFiles,modelDocs=false,modelTests=false" \
    --model-name-mappings "$NAME_MAP" \
    --inline-schema-name-mappings "$NAMES" \
    --additional-properties="$PROPS" \
    >/dev/null

# src/generated/mod.rs is HAND-WRITTEN and is not regenerated.
rm -rf src/generated/models
mkdir -p src/generated
cp -R .gen/src/models src/generated/models

rm -rf .gen

# Every date member reads through src/dates.rs, which takes only the form the
# spec's `format` names: chrono's own serde reader is a relaxed one, and took
# `2026-10-5` or `+0500` as some date (dates.rs). A date member in a shape
# these five do not rewrite stops the script, rather than reading through
# chrono unnoticed.
perl -0777 -pi -e '
    my $dt = qr/chrono::DateTime<chrono::FixedOffset>/;
    s/(#\[serde\(\s*rename = "\w+",\s*deserialize_with = ")Option::deserialize("\s*\)\]\s+pub \w+: Option<$dt>,)/${1}crate::dates::option_date_time$2/g;
    s/(#\[serde\(\s*rename = "\w+",\s*default,\s*)with = "::serde_with::rust::double_option"(,\s*skip_serializing_if = "Option::is_none",?\s*\)\]\s+pub \w+: Option<Option<$dt>>,)/${1}deserialize_with = "crate::dates::double_option_date_time", serialize_with = "::serde_with::rust::double_option::serialize"$2/g;
    s/(#\[serde\(\s*rename = "\w+")(\s*\)\]\s+pub \w+: $dt,)/$1, deserialize_with = "crate::dates::date_time"$2/g;
    s/(#\[serde\(\s*rename = "\w+")(\s*\)\]\s+pub \w+: chrono::NaiveDate,)/$1, deserialize_with = "crate::dates::date"$2/g;
    s/(#\[serde\(\s*rename = "\w+",)(\s*skip_serializing_if = "Option::is_none",?\s*\)\]\s+pub \w+: Option<chrono::NaiveDate>,)/$1 default, deserialize_with = "crate::dates::option_date",$2/g;
' src/generated/models/*.rs
if perl -0777 -ne 'while (/(#\[serde\((?:[^\]]|\n)*?\)\])\s+pub \w+: [^\n]*chrono::/g) { print "$1\n" unless $1 =~ /crate::dates::/ }' src/generated/models/*.rs | grep . ; then
    echo "a date member above reads through chrono's relaxed parser: teach this script its shape" >&2
    exit 1
fi

# A `type: object` with no properties is generated as serde_json::Value, which
# takes any JSON at all, so a `sample` row of `1` or `null` came back as the
# answer (5.9.4). Each one reads through src/objects.rs, and one in another
# shape stops the script, as a date member does.
perl -0777 -pi -e '
    s/(#\[serde\(rename = "\w+", skip_serializing_if = "Option::is_none")(\)\]\s+pub \w+: Option<std::collections::HashMap<String, Vec<serde_json::Value>>>,)/$1, default, deserialize_with = "crate::objects::option_object_lists"$2/g;
' src/generated/models/*.rs
if perl -0777 -ne 'while (/(#\[serde\((?:[^\]]|\n)*?\)\])\s+pub \w+: [^\n]*serde_json::Value/g) { print "$1\n" unless $1 =~ /crate::objects::/ }' src/generated/models/*.rs | grep . ; then
    echo "an object member above reads as any JSON value: teach this script its shape" >&2
    exit 1
fi

# The AS's `country` and `rpki_status` are held back as Option<String> above,
# while the API serves both on every answer, so each still reads as required:
# an answer without one, or with a null there, is one this client cannot read,
# as it is for any other required member. A held member in another shape stops
# the script.
for member in country rpki_status; do
    MEMBER="$member" perl -0777 -pi -e '
        my $m = $ENV{MEMBER};
        s/(#\[serde\(rename = "$m",) (skip_serializing_if = "Option::is_none"\)\]\s+pub $m: Option<String>,)/$1 deserialize_with = "crate::held::required", $2/
            or die "Asn no longer has an optional $m: teach this script its shape\n";
    ' src/generated/models/asn.rs
done

# The held AS type the wire leaves out reads "". src/lookup.rs keeps which
# members the wire left out, for the middleware. A member that the generator
# stops emitting as a plain `String` stops the script. The next major types it
# `Option<String>`.
perl -0777 -pi -e '
    s/(#\[serde\(rename = "type")(\)\]\s+pub r#type: String,)/$1, default$2/
        or die "Asn.type is no plain String member: teach this script its shape\n";
' src/generated/models/asn.rs

# The held `is_vpn` the wire leaves out reads false, and the docs say what that
# false means. src/lookup.rs keeps which members the wire left out, for the
# middleware. serde's `default` takes an ABSENT member only, so a null or a
# value that is no boolean still fails the call. A member the generator stops
# emitting as a plain `bool` stops the script.
perl -0777 -pi -e '
    s/(\n    \/\/\/ [^\n]*)(\n    #\[serde\(rename = "is_vpn")(\)\]\n    pub is_vpn: bool,)/$1\n    \/\/\/\n    \/\/\/ Past a free key\x27s organization\x27s full answers for the day `trial_expired` is true and the answer leaves it out: it reads `false` then, meaning "not in this answer", never "not a VPN".$2, default$3/
        or die "LookupResponse.is_vpn is no documented plain bool member: teach this script its shape\n";
' src/generated/models/lookup_response.rs

# The `first_seen` and `last_seen` held back as strings above are still dates
# on the wire, so each reads through src/dates.rs, which refuses anything but
# `YYYY-MM-DD` on a day that exists and keeps the value as served. A held member
# in another shape stops the script.
for model in bot_detail ssh_detail smtp_detail web_detail dns_resolver_detail bit_torrent_detail; do
    for member in first_seen last_seen; do
        MEMBER="$member" perl -0777 -pi -e '
            my $m = $ENV{MEMBER};
            s/(#\[serde\(rename = "$m",) (skip_serializing_if = "Option::is_none"\)\]\s+pub $m: Option<String>,)/$1 default, deserialize_with = "crate::dates::option_date_string", $2/
                or s/(#\[serde\(rename = "$m")(\)\]\s+pub $m: String,)/$1, deserialize_with = "crate::dates::date_string"$2/
                or die "no $m held back as a string here: teach this script its shape\n";
        ' "src/generated/models/$model.rs"
    done
done

# A closed vocabulary in an ANSWER is the API's to extend, and an exhaustive
# enum failed the whole call on a value it was not built with (5.14.0). Each
# generated enum is opened: `#[non_exhaustive]`, no `Copy`, and a last variant,
# `Other`, carrying the value as served, while a number or a null still fails.
# `Other` rather than `Unknown`, which `Outcome` already has for the API's
# `unknown`. The generated `Display` goes too, since its match has no arm for
# `Other`; src/enums.rs writes one for every enum. An enum in another shape
# stops the script.
perl -0777 -pi -e '
    s/#\[derive\(Clone, Copy, (Debug, Eq, PartialEq, Ord, PartialOrd, Hash, Serialize, Deserialize)\)\]\npub enum (\w+) \{\n((?:    #\[serde\(rename = "[^"]+"\)\]\n    \w+,\n)+)\n?\}/#[derive(Clone, $1)]\n#[non_exhaustive]\npub enum $2 {\n$3    \/\/\/ A value this release was not built with, as the API served it.\n    #[serde(untagged)]\n    Other(String),\n}/g;
    s/\nimpl std::fmt::Display for \w+ \{\n.*?\n\}\n//gs;
' src/generated/models/*.rs
if grep -h -B1 '^pub enum' src/generated/models/*.rs | grep -v -e '^pub enum' -e '^#\[non_exhaustive\]$' -e '^--$' ; then
    echo "an enum above refuses a value it was not built with: teach this script its shape" >&2
    exit 1
fi

# The repo is rustfmt-clean and CI gates on it, so the generator's output is
# normalized here rather than left as a diff for the next `cargo fmt` to find.
./scripts/cargo.sh fmt

echo "regenerated src/generated/models from spec/openapi.yaml"
grep -m1 '^  version:' spec/openapi.yaml
