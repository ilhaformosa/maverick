#!/usr/bin/env bash
# Compare the installed files from two native archives on loopback.
set -euo pipefail
umask 077
export LC_ALL=C
[[ $# -eq 2 ]] || { echo "usage: $0 BASELINE_ARCHIVE|--all-published CANDIDATE_ARCHIVE" >&2; exit 1; }
if [[ "${MAVERICK_STABLE_JOBS-1}" != 1 ]]; then
  echo "Use one live installation at a time" >&2
  exit 2
fi
candidate_archive="$(cd "$(dirname "$2")" && pwd)/$(basename "$2")"
script_dir="$(cd "$(dirname "$0")" && pwd)"
target="$(rustc -vV | awk '/^host:/ {print $2}')"
case "$(uname -sm)/$target" in
  "Darwin arm64/aarch64-apple-darwin" | "Linux x86_64/x86_64-unknown-linux-gnu") ;;
  *) echo "unsupported native host" >&2; exit 1 ;;
esac

# Published versions in order: version, tagged commit, macOS SHA-256, Linux SHA-256.
baselines=(
  "1.2.0 4ff413039a39aaa1a157080ca233e64dfe87bcb1 e6e109978168dd9b89f9d5a5db9eb75cc31da0e9fcc700f1638c3b0735ca6a71 9fbe1664cc4b4f7ff321ff66149a525e4a2f142b36e1617b53948d28786c5bf2"
  "1.2.1 e9c3673879a4e42870c76095521ff2f382c73ea2 fa4b06f000402a6b2707de05bb9bb68e828a230e31c4bfb2176c9829fba60238 683383108b2281989222ca7265c1f3d5446cef243e64c76d72aa1f0625ca1b84"
  "1.2.2 04049de772722bb6dce1d5b92e5e163b1d56a78d 403c64540ba289423470c6a0250c63ce73c02381f5c0ac405ad8cdc40cceac8b ff53efb0b9cfd3a3ad82e495d49a204d05fd743e13455babda3a635fd7d36cd5"
  "1.2.3 69a3cc8441becd5b22cc6d763d33f54213d049f7 f27077c3d0209b0b3c5418ac83f1621ba8cded16f89eaca87c700cefd18365ee 24e22d78bcf26936e16134c6ff47e720577b77005b4c10c75cfadd660fda5c7e"
  "1.2.4 ff6aed211883942bf53d46993fccf2c4a57323f1 7bb443f0e28f6417b574456240490467110c6731f5e8858336ca69c543de97da c883f73f407f22111ec9e2db27d6984b214343fc44177498b1e6d8336861e6fa"
  "1.2.5 294150675f085b24a5db71a6e15bd341526d2880 c8614bf6fd81759e61544277e1b06e9c585322036cae657780750411affdcac9 b3e4f0977cca1f643afa35a2b355cf0deacd7509222ae1c0ca948a8456a3445c"
  "1.2.6 78aa299b5d7535f78f9cdcdf8027d51be3dec353 c335ee647a17119cf2b7ef0f2f2237378a15806cf94810c198ece79414f1898e 4ba3c39051aa1d223f16f19dbfb5c6e9be4708effd7718390409315a454054d1"
  "1.2.7 83a09cd8c8e3b3a491bd8e880bbf4e90ea9f3833 7655b3a05349ef30c5a707709f95b11e53bc8107babaf23736d2243640f7146b 6db2d39c9300c644153c6ee69fe420f3b2f962709a1bfd32eda5e0621fd72594"
  "1.2.8 c0c065964623346588c382e43c33c41499567e4e 8935d41d069cd6be4dd6d990ae1397fc6e554d77f56a827e985c44a419e69734 3f3065d01a3b136089ec3488f37e65039ce7048c65088655720c99e9bb1fdbbb"
  "1.3.0 270e1c95f7126dc92e0f6e980165d5e38ab1f500 a01340c6e204815c427b34c7a6edb81e610d65e5b204075739b4cd2c384f328a a4e53f80f55c41957a08c0848cf50e0f8f81a7afc7b0d519dd9f788eb4088fe2"
  "1.3.1 72caf06e70b64067d711a393892d5822c31bf3f4 886f5429c87f9f2a79b516a0c5a4e413b6e879bc590e0b042266f547fd832783 db23543dddad9117d51eb7e5d815becbf3b1c3db4f54ece5ef6a18c87535f609"
)
# Use the same pins as the offline download check for recent releases.
manifest_versions="$("$script_dir/release-channel.sh" --list manifests)"
while IFS= read -r release; do
  manifest="$script_dir/../docs/releases/v$release.manifest"
  pins="$(awk -v prefix="maverick-$release-pilot-" '
    $1 == "commit" { commit=$2; commit_count++ }
    $2 == (prefix "aarch64-apple-darwin.tar.gz") { mac=$1; mac_count++ }
    $2 == (prefix "x86_64-unknown-linux-gnu.tar.gz") { linux_sha=$1; linux_count++ }
    END { if (commit_count == 1 && mac_count == 1 && linux_count == 1) print commit, mac, linux_sha }
  ' "$manifest")"
  read -r revision mac_sha linux_sha <<<"$pins"
  [[ "$revision" =~ ^[0-9a-f]{40}$ && "$mac_sha" =~ ^[0-9a-f]{64}$ && "$linux_sha" =~ ^[0-9a-f]{64}$ ]] || {
    echo "Invalid published identity for $release" >&2
    exit 1
  }
  baselines+=("$release $revision $mac_sha $linux_sha")
done <<<"$manifest_versions"
latest="${baselines[${#baselines[@]}-1]%% *}"
selection="$1"
if [[ "$selection" != --all-published ]]; then
  selection="$(cd "$(dirname "$selection")" && pwd)/$(basename "$selection")"
fi
if [[ -n "${MAVERICK_ROLE_COMPARISON:-}" ]]; then
  if [[ "$target" != x86_64-unknown-linux-gnu ||
        ! "$MAVERICK_ROLE_COMPARISON" =~ ^(forward|reverse)$ ||
        ( "$selection" != --all-published && "${selection##*/}" != "maverick-$latest-pilot-$target.tar.gz" ) ]]; then
    echo "Worker comparison needs forward or reverse on Linux with the latest baseline" >&2
    exit 2
  fi
fi
cd "$script_dir/.."
hash_file() {
  if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1"; else shasum -a 256 "$1"; fi | awk '{print $1}'
}
revision="$(git rev-parse HEAD)"
version="$(awk -F'"' '/^version =/ {print $2; exit}' Cargo.toml)"
# All Stable versions must have a pinned baseline in the declared order.
# The only possible exception is the workspace candidate at the very end.
accepted="$("$script_dir/release-channel.sh" --list stable)"
published="$(printf '%s\n' "${baselines[@]%% *}")"
if [[ "$accepted" != "$published" && "$accepted" != "$published"$'\n'"$version" ]]; then
  echo "Stable versions and published package identities disagree" >&2
  exit 1
fi
scratch="$(mktemp -d)"
# Never include command lines, file paths, YAML or process output in these markers.
phase=initialization
phase_version=candidate
phase_start=$SECONDS
passed=0
pids=()
complete_stage() {
  printf 'package stage ok: %s %s %s (%ss)\n' "$target" "$phase_version" "$phase" "$((SECONDS-phase_start))"
}
stage() {
  complete_stage
  phase="$1"
  phase_version="${2:-candidate}"
  phase_start=$SECONDS
  printf 'package stage start: %s %s %s\n' "$target" "$phase_version" "$phase"
}
finish() {
  local status=$?
  local result=passed
  if (( ${#pids[@]} )); then wait "${pids[@]}" || true; fi
  if (( status != 0 )); then result=failed; fi
  printf 'package review %s: %s %s %s exit=%s completed=%s elapsed=%ss\n' \
    "$result" "$target" "$phase_version" "$phase" "$status" "$passed" "$SECONDS"
  if [[ -n "${GITHUB_STEP_SUMMARY:-}" ]]; then
    printf '\n### Package review %s\n\n%s · %s · %s · exit %s · %s baselines completed · %ss\n' \
      "$result" "$target" "$phase_version" "$phase" "$status" "$passed" "$SECONDS" >>"$GITHUB_STEP_SUMMARY"
  fi
  rm -rf "$scratch"
  exit "$status"
}
trap finish EXIT
stage candidate-identity
candidate_sha="$(hash_file "$candidate_archive")"
./scripts/verify-pilot-artifact.sh --archive "$candidate_archive" --expected-version "$version" \
  --expected-revision "$revision" --expected-target "$target" --verification-level static
mkdir "$scratch/candidate"
tar -xzf "$candidate_archive" -C "$scratch/candidate" maverick-pilot/maverick
export MAVERICK_CANDIDATE_CLI="$scratch/candidate/maverick-pilot/maverick"
candidate_cli_sha="$(hash_file "$MAVERICK_CANDIDATE_CLI")"

# Global macOS socket memory can run out while process memory still looks
# healthy. Keep just the aggregate counts outside the timed traffic.
transport_context() {
  if [[ "$target" == x86_64-unknown-linux-gnu ]]; then
    echo "Linux transport context $1"
    bash ./scripts/linux-transport-context.sh
    return
  fi
  netstat -m 2>/dev/null | awk -v phase="$1" '
    /^[0-9]+\/[0-9]+ mbuf [0-9]+KB clusters in use/ {
      split($1, used, "/"); kib += used[1] * ($3 + 0); seen = 1
    }
    /^[0-9]+ requests? for memory denied/ { denied = $1 }
    END {
      printf "macOS network memory %s clusters_kib=%s denied=%s\n", phase,
        seen ? kib : "unknown", length(denied) ? denied : "unknown"
    }' || echo "macOS network memory unavailable"
}

prepare_baseline() {
  local base_archive="$1" baseline_version="$2" baseline_revision="$3" baseline_sha="$4"
  local baseline_dir="$scratch/$baseline_version"
  [[ "$(hash_file "$base_archive")" == "$baseline_sha" ]] || {
    echo "published baseline digest mismatch: $baseline_version" >&2
    return 1
  }
  ./scripts/verify-pilot-artifact.sh --archive "$base_archive" --expected-version "$baseline_version" \
    --expected-revision "$baseline_revision" --expected-target "$target" --verification-level static || return 1
  mkdir "$baseline_dir" || return 1
  tar -xzf "$base_archive" -C "$baseline_dir" maverick-pilot/maverick
}

test_baseline() {
  local baseline_version="$1" baseline_revision="$2" baseline_sha="$3"
  local baseline_dir="$scratch/$baseline_version"
  export MAVERICK_BASELINE_VERSION="$baseline_version"
  export MAVERICK_BASELINE_CLI="$baseline_dir/maverick-pilot/maverick"
  if [[ ${MAVERICK_STAGE_H2:-} == true ]]; then
    case "$baseline_version" in
      1.14.0)
        old_archive_sha="$baseline_sha"
        old_cli_sha="$(hash_file "$MAVERICK_BASELINE_CLI")" ;;
      1.15.0)
        study_archive_sha="$baseline_sha"
        study_cli_sha="$(hash_file "$MAVERICK_BASELINE_CLI")" ;;
    esac
  fi
  if [[ "$baseline_version" == 1.2.6 ]]; then
    stage legacy-link-migration "$baseline_version"
    migration=published_1_2_6_reexports_legacy_profile_links
    cargo test --locked -p maverick-cli --no-default-features --features experimental-h3 \
      --test config_handoff "$migration" -- --exact --ignored | tee "$baseline_dir/migration"
    grep -Fxq "test $migration ... ok" "$baseline_dir/migration"
  fi
  # From 1.3.3 onward, include both H3 directions. The latest peer
  # already runs this test in the full installed group below.
  if [[ "$baseline_version" != "$latest" && "$baseline_version" != 1.2.* &&
        "$baseline_version" != 1.3.[012] ]]; then
    stage h3-bidirectional "$baseline_version"
    local legacy=bulk::installed::h3_in_both_directions
    "$h3_driver" "$legacy" --exact --ignored | tee "$baseline_dir/legacy"
    grep -Fxq "test $legacy ... ok" "$baseline_dir/legacy"
  fi
  # Run the handoff suite once per native candidate, using the same installed
  # executable as the current-stable upgrade drill.
  if [[ "$baseline_version" == "$latest" ]]; then
    # Reuse these verified native executables. Keep rate and CPU as evidence
    # only. Corruption, bad admissions or failed cross-version exchanges fail CI.
    stage h2-paused-readers-h3-profiles-and-shared-uploads "$baseline_version"
    local native_status=0
    transport_context before
    "$h3_driver" bulk::installed:: bulk::efficiency::paused_readers \
      --ignored --test-threads=1 --nocapture |
      tee "$scratch/installed" || native_status=$?
    transport_context after
    (( native_status == 0 )) || return "$native_status"
    stage native-profile-coverage "$baseline_version"
    # Package profiles, stalled H2 streams, interrupted shared uploads and
    # both upgrade directions. Only the candidate runs the H2 sharing test.
    grep -Fq 'test result: ok. 4 passed; 0 failed;' "$scratch/installed"
    # Check the planned comparison, never set a hosted throughput threshold.
    jq -eRn '
      [inputs | capture("paused_readers (?<data>[{].*[}])$").data | fromjson
       | [.route,.upload]] | sort ==
        [["h2",false],["h2",true],["h2-rustls",false],["h2-rustls",true]]
    ' "$scratch/installed" >/dev/null
    jq -eRn '
      [inputs | capture("native_profile (?<data>[{].*[}])$").data | fromjson
       | select(.client_workers==null and .server_workers==null)]
      | group_by(.carrier)
      | map(.[0].carrier) == ["h2","h3"] and
        all(.[]; map(.candidate)==[false,true,true,false,true,false,false,true]
                 and all(.[]; (.samples|length)==3
                   and all(.samples[].cpu_ms;
                       (keys==["download","duplex","upload"]) and
                       all(.[]; length==2 and all(.[];
                         [.total,.user,.system] | all(.[]; type=="number" and .>=0))))))
    ' "$scratch/installed" >/dev/null
    stage shared-h3-delivery-coverage "$baseline_version"
    jq -eRn -f scripts/check-shared-window.jq "$scratch/installed" >/dev/null || {
      echo "Shared H3 evidence rejected by $(jq --version)" >&2
      exit 1
    }
    # Package compatibility can pass even when a pressure trial loses replies.
    # Reuse the recorded trials. The fixed transfer sends UDP from one client.
    if [[ -n "${GITHUB_STEP_SUMMARY:-}" ]]; then
      {
        printf '\n### H3 native UDP under load (default workers)\n\n'
        echo '| Program | Load | TCP clients | Sent | At target | App replies | Client handoff drops | Max task gap (ms) | Late from send | Late from plan | Short TCP in load |'
        echo '|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|'
        jq -enRr '
          def total: if all(.[]; type == "number") then add else null end;
          inputs | capture("native_(?<load>pressure|window|catchup|shared) (?<data>[{].*[}])$")
          | .load as $load | .data | fromjson | select(.workers == [null, null])
          | (.sent_target_reply // [([.samples[].udp.sent_in_window] | total),
              ([.samples[].udp.at_target] | total), ([.samples[].udp.replies] | total)]) as $counts
          | (if .samples and $load != "shared" then [.samples[].client.quic.inbound_datagram_drops] | total
             else .primary_datagrams.inbound_datagram_drops end) as $drops
          | (if .candidate then "Candidate" else "Baseline" end) as $program
          | ({pressure:"Fixed bytes", window:"Fixed time", catchup:"Sender pause",
              shared:"16 targets, 1 connection, \(.requested_pause_ms // 0) ms server pause"}[$load]) as $mode
          | (if .driver_gap_us then (.driver_gap_us / 1000 | round) else null end) as $gap
          | (if .samples then [([.samples[].udp.over_100ms] | total), ([.samples[].udp.scheduled_over_100ms] | total)]
             else [null, null] end) as $late
          | ([.clients] + $counts + [$drops, $gap] + $late + [.short_in_window] | map(if type == "number" then tostring else "n/a" end))
          | if $counts[0] != $counts[2] then .[3] = ("**" + .[3] + "**") else . end
          | "| " + (([$program, $mode] + .) | join(" | ")) + " |"
        ' "$scratch/installed"
        echo
        echo 'Late counts are received replies over 100 ms from actual or planned send, including the intentional pause in the latter. Short TCP counts requests fully inside the load window out of 32.'
        printf '\n### Shared H3 delivery and recovery\n\n'
        echo '| Program | Pause (ms) | Before local receipt | Client queue (UDP messages) | Server queue (QUIC packets) | QUIC loss up / down | Late up / echo / down / combined | Longest TCP gap (ms) | Host receive buffer drops |'
        echo '|---|---:|---:|---:|---:|---|---|---:|---:|'
        jq -enRr '
          inputs | capture("native_shared (?<data>[{].*[}])$").data | fromjson
          | .delivery as $d
          | [(if .candidate then "Candidate" else "Baseline" end),
             (.requested_pause_ms // 0), ($d.counts.sent - $d.counts.local_received),
             $d.transport.client_queue_full, $d.transport.server_queue_full,
             ([$d.transport.client_loss, $d.transport.server_loss] | join(" / ")),
             ($d.late | [.upload, .echo, .download, .combined] | join(" / ")),
             (.short_progress.longest_completion_gap_us / 1000 | round),
             (.host_delta.receive_full // "n/a")]
          | "| " + join(" | ") + " |"
        ' "$scratch/installed"
        echo
        echo 'Each shared run verified a new TCP exchange and a UDP reply on the same connection after the window. Host drops include other applications. Missing counters stay unavailable.'
        printf '\n### Single-stream repeatability (64 MiB, default workers)\n\n'
        if cmp -s "$MAVERICK_BASELINE_CLI" "$MAVERICK_CANDIDATE_CLI"; then
          echo 'Both roles used identical executables. Any difference measures variation.'
        fi
        echo 'Each mode ran ABBA then BAAB. Both programs use the same reporting options.'
        echo
        echo '| Mode | Program | Download (Mbps) | Upload (Mbps) | Duplex (Mbps) | CPU (ms/GiB) |'
        echo '|---|---|---:|---:|---:|---:|'
        jq -enRr '
          inputs | capture("native_profile (?<data>[{].*[}])$").data | fromjson
          | select(.client_workers==null and .server_workers==null)
          | (if .candidate then "Candidate" else "Baseline" end) as $program
          | [.carrier,$program,([.samples[].download_mbps]|sort|.[1]|round),
             ([.samples[].upload_mbps]|sort|.[1]|round),([.samples[].duplex_mbps]|sort|.[1]|round),
             ((.client_cpu_per_gib+.server_cpu_per_gib)*1000|round)]
          | "| " + (map(tostring) | join(" | ")) + " |"
        ' "$scratch/installed"
      } >>"$GITHUB_STEP_SUMMARY"
    fi
    # Keep every existing load. Separately verify that the original TCP
    # stream and UDP sessions survive and that new work uses the same pool.
    stage retained-h3-sessions "$baseline_version"
    MAVERICK_STARTUP_CASES=one,auto,auto-one MAVERICK_STARTUP_BLOCKS=1 \
      "$h3_driver" --exact bulk::startup_controls --ignored --nocapture --test-threads=1 |
      tee "$scratch/retained"
    grep -Fq 'test result: ok. 1 passed; 0 failed;' "$scratch/retained"
    jq -eRn '
      [inputs | capture("startup_window (?<data>[{].*[}])$").data | fromjson] |
        (map(.order)==[range(12)]) and
        (map(.case)==["one","one","auto","auto","auto-one","auto-one",
                      "auto-one","auto-one","auto","auto","one","one"]) and
        (map(.candidate)==[false,true,true,false,false,true,true,false,false,true,true,false]) and
        all(.[]; (.sample.coverage|length)==16 and .sample.retained_progress.recovery_after_load == true
                 and .sample.associations==(if .case=="auto" then 16 else 1 end)
                 and (.sample.duplex_probe | .bytes_each_way==4194304 and (.after_load_us | type=="number")
                   and (.seconds | length==2 and all(.[]; type=="number" and .>0))
                   and (.setup_ms | length==2 and all(.[]; type=="number" and .>=0))))
    ' "$scratch/retained" >/dev/null
    local native_os=macos summary
    local logs=("$scratch/installed" "$scratch/retained" "$scratch/app-endpoints")
    if [[ "$target" == x86_64-unknown-linux-gnu ]]; then
      # Calibrate runtime selection and constrained workers with identical
      # bytes. Keep slow observations, without enforcing runner speed.
      native_os=linux
      logs+=("$scratch/routes")
      stage linux-h3-routes "$baseline_version"
      MAVERICK_BASELINE_CLI="$MAVERICK_CANDIDATE_CLI" MAVERICK_STARTUP_PAIR=same \
        MAVERICK_STARTUP_CASES=cold,auto,fixed-dual,auto-fixed,fixed-single,auto-single,one,auto-one \
        MAVERICK_STARTUP_BLOCKS=1 \
        "$h3_driver" --exact bulk::startup_controls --ignored --nocapture --test-threads=1 |
        tee "$scratch/routes"
      grep -Fq 'test result: ok. 1 passed; 0 failed;' "$scratch/routes"
      jq -eRn '
        [inputs | capture("startup_window (?<data>[{].*[}])$").data | fromjson] |
          (map(.order)==[range(32)]) and
          (group_by([.case,.sample.route,.sample.listener,.sample.requested_workers_per_process])
           | map([.[0].case,.[0].sample.route,.[0].sample.listener,
                  .[0].sample.requested_workers_per_process,length])) ==
          [["auto","auto","dual",null,4],["auto-fixed","auto","h3",null,4],
           ["auto-one","auto","dual",null,4],["auto-single","auto","dual",1,4],
           ["cold","h3","h3",null,4],["fixed-dual","h3","dual",null,4],
           ["fixed-single","h3","h3",1,4],["one","h3","h3",null,4]] and
          all(.[]; .sample.associations==(if .case=="one" or .case=="auto-one" then 1 else 16 end)) and
          all(.[]; (.sample.coverage|length)==16 and .sample.retained_progress.recovery_after_load == true
                   and (.sample.duplex_probe.seconds | length==2 and all(.[]; type=="number" and .>0)))
      ' "$scratch/routes" >/dev/null
    fi

    # Compare the same client with the original socket shared by the
    # driver, an independent reader and separate sender and reader.
    stage h3-app-endpoints "$baseline_version"
    MAVERICK_BASELINE_CLI="$MAVERICK_CANDIDATE_CLI" MAVERICK_STARTUP_PAIR=same \
      MAVERICK_STARTUP_CASES=auto-one-local,auto-one-reader,auto-one-split \
      MAVERICK_STARTUP_BLOCKS=1 \
      "$h3_driver" --exact bulk::startup_controls --ignored --nocapture --test-threads=1 |
      tee "$scratch/app-endpoints"
    grep -Fq 'test result: ok. 1 passed; 0 failed;' "$scratch/app-endpoints"
    jq -eRn --arg executable "$candidate_cli_sha" -f scripts/check-app-window.jq \
      "$scratch/app-endpoints" >/dev/null || {
      echo "Incomplete H3 application evidence" >&2
      return 1
    }
    stage h3-recovery-coverage "$baseline_version"
    summary="$(jq -cenR --arg os "$native_os" -f scripts/summarize-h3.jq "${logs[@]}")" || return 1
    echo "H3 recovery and endpoint observations $summary"
    jq -e '.matrix_complete and .timing_complete and .unknown_recovery == 0 and .failed_recovery == 0' \
      <<<"$summary" >/dev/null || {
      echo "Incomplete H3 recovery or timing evidence" >&2
      return 1
    }
    if [[ -n "${GITHUB_STEP_SUMMARY:-}" ]]; then
      jq -r '"\n### H3 recovery across workloads\n\n" +
        "\(.recovery_windows) of \(.windows) windows verified \(.recovery_pairs) fresh TCP and UDP pairs. " +
        "\(.fixed_without_recovery) fixed-byte windows had no independent recovery check. " +
        "Application sockets with missing replies: \(.affected_app_sockets). " +
        "Socket drops: \(.app_socket_drops // "n/a") (\(.unknown_app_readings) unavailable readings)."' \
        <<<"$summary" >>"$GITHUB_STEP_SUMMARY"
    fi
    if [[ "$native_os" == linux ]]; then
      # Keep the normal workload and the application's own socket limits
      # intact above. Only these eight same-executable controls request sizes.
      stage h3-application-buffers "$baseline_version"
      MAVERICK_BASELINE_CLI="$MAVERICK_CANDIDATE_CLI" MAVERICK_STARTUP_PAIR=same \
        MAVERICK_STARTUP_CASES=buffer-one,buffer-many MAVERICK_STARTUP_BLOCKS=1 \
        "$h3_driver" --exact bulk::startup_controls --ignored --nocapture --test-threads=1 |
        tee "$scratch/app-buffers"
      grep -Fq 'test result: ok. 1 passed; 0 failed;' "$scratch/app-buffers"
      summary="$(jq -cenR --arg mode buffers -f scripts/summarize-h3.jq "$scratch/app-buffers")" || return 1
      echo "H3 application receive buffers $summary"
      if [[ -n "${GITHUB_STEP_SUMMARY:-}" ]]; then
        jq -r '
          "\n### Linux application receive buffers\n",
          "| Case | Separation | Goal (B) | Reported sizes (B) | Status | Missing replies | Affected socket drops |",
          "|---|---|---:|---|---|---:|---:|",
          (.[] as $group | $group.levels[] |
            [$group.case, $group.separation, .goal_bytes, (.actual_bytes | map(tostring) | join(", ")),
             .status, .missing_replies, (.app_socket_drops // "n/a")] | "| " + (map(tostring) | join(" | ")) + " |")
        ' <<<"$summary" >>"$GITHUB_STEP_SUMMARY"
      fi
      # Opt in only for the selected paired Linux jobs. Keep the legacy
      # matrix, its time limit and its record counts independent.
      if [[ -n "${MAVERICK_ROLE_COMPARISON:-}" ]]; then
        stage linux-worker-comparison "$baseline_version"
        local driver_sha
        driver_sha="$(hash_file "$h3_driver")"
        echo "Linux worker comparison $MAVERICK_ROLE_COMPARISON driver $driver_sha"
        "$h3_driver" --exact bulk::role_comparison --ignored --nocapture --test-threads=1 |
          tee "$scratch/roles"
        grep -Fq 'test result: ok. 1 passed; 0 failed;' "$scratch/roles"
        jq -eRn --arg mode roles --arg direction "$MAVERICK_ROLE_COMPARISON" \
          --arg executable "$candidate_cli_sha" -f scripts/summarize-h3.jq "$scratch/roles" >/dev/null || {
          echo "Incomplete Linux worker comparison" >&2
          return 1
        }
      fi
    fi
    stage independent-sdk "$baseline_version"
    MAVERICK_CONSUMER_DRIVER="$h3_driver" ./scripts/test-sdk-consumer.sh
    stage configuration-handoff "$baseline_version"
    cargo test --locked -p maverick-cli --no-default-features --features experimental-h3 --test config_handoff
    cargo test --locked -p maverick-cli --no-default-features --features experimental-h3 \
      --test config_handoff portable_profile::starter_settings_match_full_templates -- --exact --ignored |
      tee "$scratch/starters"
    grep -Fxq 'test portable_profile::starter_settings_match_full_templates ... ok' "$scratch/starters"
    stage listener-check-and-restart "$baseline_version"
    "$h3_driver" preflight_and_restart --test-threads=1 | tee "$scratch/preflight"
    grep -Fxq 'test local_client_preflight_and_restart ... ok' "$scratch/preflight"
    grep -Fxq 'test local_server_preflight_and_restart ... ok' "$scratch/preflight"
    grep -Fxq 'test staged_client_preflight_and_restart ... ok' "$scratch/preflight"
    stage transport-policy "$baseline_version"
    "$h3_driver" pq_tls:: --test-threads=1 | tee "$scratch/pq"
    grep -Fxq 'test pq_tls::pq_tls_reports_direct_groups_and_auto_fallback ... ok' "$scratch/pq"
    grep -Fxq 'test pq_tls::pq_tls_distinguishes_hybrid_edge_and_classical_origin ... ok' "$scratch/pq"
    stage prepared-credential-recovery "$baseline_version"
    local prepared=credential_rollover::prepared_rotation_and_server_summary
    "$h3_driver" "$prepared" --exact | tee "$scratch/prepared"
    grep -Fxq "test $prepared ... ok" "$scratch/prepared"
    rollover=credential_rollover::packaged_credential_rollover_and_restore
    for executable in "$MAVERICK_BASELINE_CLI" "$MAVERICK_CANDIDATE_CLI"; do
      local role=baseline
      if [[ "$executable" == "$MAVERICK_CANDIDATE_CLI" ]]; then role=candidate; fi
      stage "credential-rollover-$role" "$baseline_version"
      MAVERICK_CANDIDATE_CLI="$executable" \
        "$h3_driver" "$rollover" --exact --ignored | tee "$scratch/rollover"
      grep -Fxq "test $rollover ... ok" "$scratch/rollover"
      echo "Credential rollover passed all four phases"
    done
  fi
  # Every baseline from 1.2.8 supports hybrid TLS. Only the candidate needs strict YAML.
  if [[ "$baseline_version" != 1.2.[0-7] ]]; then
    stage hybrid-interoperability "$baseline_version"
    pairing=pq_tls::strict_with_published_hybrid_peer
    "$h3_driver" "$pairing" --exact --ignored | tee "$baseline_dir/pairing"
    grep -Fxq "test $pairing ... ok" "$baseline_dir/pairing"
  fi
  stage installation-upgrade-restore "$baseline_version"
  "$matrix_driver" package_interop::stable_patch_package_interop --exact --ignored --nocapture |
    tee "$baseline_dir/result"
  grep -Fxq 'Stable patch package matrix: 30/30 passed' "$baseline_dir/result"
  [[ "$(hash_file "$candidate_archive")" == "$candidate_sha" ]] || {
    echo "candidate archive changed during interop" >&2
    return 1
  }
  printf 'Verified %s: baseline %s (%s) %s, candidate %s (%s) %s\n' \
    "$target" "$baseline_version" "$baseline_revision" "$baseline_sha" "$version" "$revision" "$candidate_sha"
}

# Prepare immutable public files together before any loopback trials.
# A caller may supply an existing directory of pairs. It is read only.
if [[ "$selection" == --all-published ]]; then
  stage published-downloads
  cache="${MAVERICK_STABLE_ARCHIVES:-}"
  if [[ -n "$cache" && ! -d "$cache" ]]; then
    echo "MAVERICK_STABLE_ARCHIVES must name a directory" >&2
    exit 1
  fi
  download=()
  reused=0
  for record in "${baselines[@]}"; do
    release="${record%% *}"
    archive="maverick-$release-pilot-$target.tar.gz"
    if [[ -n "$cache" && -f "$cache/$archive" && -f "$cache/$archive.sha256" ]]; then
      cp "$cache/$archive" "$cache/$archive.sha256" "$scratch/"
      reused=$((reused+1))
      continue
    fi
    for file in "$archive" "$archive.sha256"; do
      download+=(-o "$scratch/$file" "https://github.com/ilhaformosa/maverick/releases/download/v$release/$file")
    done
  done
  printf 'Reused %s published pairs pending full verification\n' "$reused"
  if (( ${#download[@]} )); then
    curl --parallel --parallel-max 4 --fail-early --fail --silent --show-error --location --retry 2 \
      --write-out '%{filename_effective} %{http_code}\n' "${download[@]}" >"$scratch/downloads" || {
      awk '$NF != 200 {sub(".*/", "", $1); print "Download failed:",$1,$NF}' "$scratch/downloads" >&2
      exit 1
    }
  fi
fi

# Compile each test target once, keeping the two original feature sets.
# Use only the paths that Cargo reports for this build and target.
test_driver() {
  local package="$1" suite="$2"
  shift 2
  cargo test --locked -p "$package" --test "$suite" "$@" --no-run --message-format=json-render-diagnostics |
    jq -ers --arg suite "$suite" '
      [.[] | select(.reason=="compiler-artifact" and .target.name==$suite
        and .target.kind==["test"] and .profile.test and .executable!=null) | .executable]
      | if length==1 then .[0] else error("missing or ambiguous test driver") end'
}

stage package-test-build
matrix_driver="$(test_driver maverick-tests end_to_end)"
h3_driver="$(test_driver maverick-cli h3_product --no-default-features --features experimental-h3)"
[[ -x "$matrix_driver" && -x "$h3_driver" ]] || {
  echo "Missing the compiled package test driver" >&2
  exit 1
}
if [[ ${MAVERICK_STAGE_H2:-} == true ]]; then
  study_driver_sha="$(hash_file "$h3_driver")"
fi

# Static inspection uses independent private directories. Reap the full
# batch on failure and start no installed program until every check passes.
selected=()
wait_for_archives() {
  local pid result=0
  for pid in "${pids[@]}"; do
    wait "$pid" || result=1
  done
  pids=()
  return "$result"
}
stage published-identity
for record in "${baselines[@]}"; do
  read -r baseline_version baseline_revision mac_sha linux_sha <<<"$record"
  archive="maverick-${baseline_version}-pilot-$target.tar.gz"
  if [[ "$selection" == --all-published ]]; then
    base_archive="$scratch/$archive"
  elif [[ "${selection##*/}" == "$archive" ]]; then
    base_archive="$selection"
  else
    continue
  fi
  baseline_sha="$linux_sha"
  if [[ "$target" == aarch64-apple-darwin ]]; then baseline_sha="$mac_sha"; fi
  selected+=("$baseline_version $baseline_revision $baseline_sha")
  prepare_baseline "$base_archive" "$baseline_version" "$baseline_revision" "$baseline_sha" &
  pids+=("$!")
  if (( ${#pids[@]} == 3 )); then wait_for_archives || exit 1; fi
done
if (( ${#pids[@]} )); then wait_for_archives || exit 1; fi
(( ${#selected[@]} )) || { echo "unsupported baseline archive" >&2; exit 1; }

# Keep live installations apart. A stopped server has to release the
# reservation before its replacement can bind the original address.
run_selected() {
  local record baseline_version baseline_revision baseline_sha
  for record in "$@"; do
    read -r baseline_version baseline_revision baseline_sha <<<"$record"
    test_baseline "$baseline_version" "$baseline_revision" "$baseline_sha"
    passed=$((passed+1))
  done
  [[ "$passed" == "$#" ]] || return 1
}
run_selected "${selected[@]}"
complete_stage

# Preserve only the verified programs outside the build cache for this comparison.
if [[ ${MAVERICK_STAGE_H2:-} == true ]]; then
  [[ ( "$target" == aarch64-apple-darwin || "$target" == x86_64-unknown-linux-gnu ) &&
     "$selection" == --all-published &&
     "${GITHUB_EVENT_NAME:-}" == pull_request && "${GITHUB_HEAD_REF:-}" == phase13/h2-file-work &&
     "${GITHUB_REPOSITORY:-}" == ilhaformosa/maverick && "${GITHUB_BASE_REF:-}" == main &&
     "$revision" == "$MAVERICK_EXPECTED_REVISION" && "$MAVERICK_BASELINE_VERSION" == 1.15.0 &&
     "$MAVERICK_BASELINE_CLI" == "$scratch/1.15.0/maverick-pilot/maverick" &&
     "$MAVERICK_CANDIDATE_CLI" == "$scratch/candidate/maverick-pilot/maverick" ]] || exit 1
  old_archive="$scratch/maverick-1.14.0-pilot-$target.tar.gz"
  study_archive="$scratch/maverick-1.15.0-pilot-$target.tar.gz"
  [[ "$(hash_file "$old_archive")" == "$old_archive_sha" &&
     "$(hash_file "$study_archive")" == "$study_archive_sha" &&
     "$(hash_file "$candidate_archive")" == "$candidate_sha" ]] || exit 1
  study="${RUNNER_TEMP:?}/h2-inputs"
  mkdir -m 700 "$study"
  cp "$h3_driver" "$study/driver"
  cp "$scratch/1.14.0/maverick-pilot/maverick" "$study/old"
  cp "$MAVERICK_BASELINE_CLI" "$study/stable"
  cp "$MAVERICK_CANDIDATE_CLI" "$study/candidate"
  cmp -s "$h3_driver" "$study/driver"
  [[ "$(hash_file "$study/driver")" == "$study_driver_sha" &&
     "$(hash_file "$study/old")" == "$old_cli_sha" &&
     "$(hash_file "$study/stable")" == "$study_cli_sha" &&
     "$(hash_file "$study/candidate")" == "$candidate_cli_sha" ]] || exit 1
  tar -xzOf "$old_archive" maverick-pilot/maverick | cmp -s - "$study/old"
  tar -xzOf "$study_archive" maverick-pilot/maverick | cmp -s - "$study/stable"
  tar -xzOf "$candidate_archive" maverick-pilot/maverick | cmp -s - "$study/candidate"
  (cd "$study" && shasum -a 256 driver old stable candidate >SHA256SUMS)
  printf '%s\n' "$revision" >"$study/revision"
fi
