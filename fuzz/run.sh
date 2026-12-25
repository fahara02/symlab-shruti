#!/bin/sh
# Runs every fuzz target for a bounded time, each from a seed corpus built from the repository's
# golden files and examples. Needs a nightly toolchain, cargo-fuzz and perl.
#
#   fuzz/run.sh [seconds per target] [targets run at once] [target ...]
#
# Corpora grow in fuzz/corpus/<target> (or $SHRUTI_FUZZ_CORPUS) and are kept between runs;
# crashes land in fuzz/artifacts/<target> (or $SHRUTI_FUZZ_ARTIFACTS). Prints a line per target.
set -eu

seconds=${1:-600}
parallel=${2:-1}
[ $# -gt 0 ] && shift
[ $# -gt 0 ] && shift
here=$(cd "$(dirname "$0")" && pwd)
root=$(dirname "$here")
corpus=${SHRUTI_FUZZ_CORPUS:-$here/corpus}
artifacts=${SHRUTI_FUZZ_ARTIFACTS:-$here/artifacts}
host=$(rustc +nightly -vV | sed -n 's/^host: //p')
golden_core=$root/crates/shruti-core/tests/golden
golden_json=$root/crates/shruti-json/tests/golden
golden_native=$root/crates/shruti-native/tests/golden

all="journal_events journal_recovery journal_file settings_json command_json server_config_toml
bench_manifest native_protocol client_frame grpc_envelope hub_session"
targets=${*:-$all}

# Seeds: one file per input, named by what it is.
seeds() {
    for name in $all; do mkdir -p "$corpus/$name"; done
    cp "$golden_core"/*.bin "$golden_core"/*.journal "$corpus/journal_events/"
    perl -e '
        use strict; use warnings;
        my ($folder, $recovery, $file) = @ARGV;
        # FNV-1a over 64 bits in 32-bit halves, so perl never leaves whole numbers.
        sub fnv1a {
            my ($hi, $lo) = (0xcbf29ce4, 0x84222325);
            for my $byte (unpack("C*", $_[0])) {
                $lo ^= $byte;
                # (hi:lo) * 0x100000001b3 = (hi:lo) * 0x1b3 + (lo << 40)
                my $lo_product = $lo * 0x1b3;
                my $carry = int($lo_product / 4294967296);
                my $new_lo = $lo_product % 4294967296;
                my $new_hi = ($hi * 0x1b3 + $carry + (($lo % 16777216) * 256)) % 4294967296;
                ($hi, $lo) = ($new_hi, $new_lo);
            }
            return pack("VV", $lo, $hi);
        }
        opendir(my $dir, $folder) or die;
        for my $name (grep { /\.(bin|journal)$/ } readdir($dir)) {
            open(my $in, "<:raw", "$folder/$name") or die;
            local $/; my $events = <$in>;
            my $record = pack("Q<", 4000) . $events;
            open(my $out, ">:raw", "$recovery/$name") or die;
            print $out pack("v", length($record)) . $record;
            open($out, ">:raw", "$file/$name") or die;
            print $out pack("V", length($record)) . fnv1a($record) . $record;
            print $out pack("V", length($record)) . fnv1a($record) . substr($record, 0, 9);
        }
    ' "$golden_core" "$corpus/journal_recovery" "$corpus/journal_file"
    perl -MJSON::PP -MMIME::Base64 -e '
        use strict; use warnings;
        my ($json, $corpus) = @ARGV;
        my $coder = JSON::PP->new->canonical;
        sub slurp { open(my $in, "<", $_[0]) or die; local $/; return <$in>; }
        sub spit { open(my $out, ">:raw", $_[0]) or die; print $out $_[1]; }
        my $fixed = decode_json(slurp("$json/fixed-dictation.json"));
        spit("$corpus/settings_json/fixed", $coder->encode($fixed->{settings}));
        my $listed = decode_json(slurp("$json/commands.json"));
        my $count = 0;
        my @lines;
        for my $command (@{$listed->{commands}}, @{$listed->{answers}}) {
            my $text = $coder->encode($command);
            spit("$corpus/command_json/$count", $text);
            my $frame = $coder->encode({ kind => "command", ask => $count, command => $command });
            spit("$corpus/client_frame/command-$count", "\x00" . $frame);
            push @lines, $frame;
            $count++;
        }
        my $open = q({"kind":"open","profile":"notes","role":"speaker","onBehalfOf":"desk"});
        my $attach = q({"kind":"attach","dictationId":"d-1","role":"viewer","receivedSeq":3});
        spit("$corpus/client_frame/open", "\x00" . $open);
        spit("$corpus/client_frame/attach", "\x00" . $attach);
        spit("$corpus/client_frame/sync", "\x00" . q({"kind":"sync","ask":9}));
        my $samples = pack("s<*", map { ($_ * 31) | 1 } 0 .. 799);
        my $sound = pack("Q<VQ<Q<", 1, 0, 0, 0) . $samples;
        spit("$corpus/client_frame/sound", "\x01" . $sound);
        my $headers = "Bearer abc\nbearer.xyz, json\nlocalhost:7700\nhttp://localhost:7700\n/v1";
        spit("$corpus/client_frame/headers", "\x02" . $headers);
        spit("$corpus/client_frame/id", "\x03d-1");
        my $pcm = MIME::Base64::encode_base64($samples, "");
        my @session;
        for my $part (0 .. 1) {
            my $start = $part * 1600;
            push @session, $coder->encode({ kind => "command", ask => 2 * $part + 1,
                command => { kind => "sound", part => $part, partStart => $start,
                             offset => 0, pcm16le => $pcm } });
            push @session, $coder->encode({ kind => "command", ask => 2 * $part + 2,
                command => { kind => "cut", part => $part, partStart => $start,
                             length => 800, voiced => JSON::PP::true } });
        }
        push @session, q({"kind":"command","ask":9,"command":{"kind":"stop","nextPart":2}});
        spit("$corpus/hub_session/speak", join("\n", @session));
        spit("$corpus/hub_session/commands", join("\n", @session[0 .. 1], @lines));
    ' "$golden_json" "$corpus"
    perl -e '
        my ($hex, $corpus) = @ARGV;
        open(my $in, "<", $hex) or die;
        while (my $line = <$in>) {
            my ($name, $bytes) = split(" ", $line);
            open(my $out, ">:raw", "$corpus/native_protocol/$name") or die;
            print $out pack("H*", $bytes);
        }
    ' "$golden_native/protocol.hex" "$corpus"
    cp "$root/crates/shruti-serve/docker/shruti.example.toml" "$corpus/server_config_toml/example"
    awk '/```toml/{keep=1; next} /```/{keep=0} keep' "$root/docs/bench.md" |
        { printf '\000'; cat; } > "$corpus/bench_manifest/docs-bench"
    awk '/```toml/{keep=1; next} /```/{keep=0} keep' "$root/docs/server.md" \
        > "$corpus/server_config_toml/docs-server"
}

run() {
    name=$1
    mkdir -p "$artifacts/$name"
    if cargo +nightly fuzz run --target "$host" -O "$name" "$corpus/$name" -- \
        -max_total_time="$seconds" -rss_limit_mb=900 -timeout=20 -print_final_stats=1 \
        -artifact_prefix="$artifacts/$name/" > "$artifacts/$name.log" 2>&1; then
        result=ok
    else
        result=CRASH
    fi
    runs=$(sed -n 's/^stat::number_of_executed_units: *//p' "$artifacts/$name.log" | tail -1)
    echo "$name: $result, ${runs:-?} runs in ${seconds}s, corpus $(ls "$corpus/$name" | wc -l)"
}

cd "$here"
seeds
cargo +nightly fuzz build --target "$host" -O >/dev/null
running=0
for name in $targets; do
    run "$name" &
    running=$((running + 1))
    if [ "$running" -ge "$parallel" ]; then
        wait
        running=0
    fi
done
wait
