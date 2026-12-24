#!/usr/bin/env bash
# Compare local query runs without publishing an analysis. Never run the app, tests or standalone tools.
set -euo pipefail
umask 077
export LC_ALL=C
cd "$(dirname "$0")/.."
fail() { echo "Swift extraction stopped ($1)" >&2; exit 1; }
[[ "$#" == 1 && ( "$1" == menu || "$1" == expanded ) ]] || fail scope
scope=$1
[[ "${GITHUB_ACTIONS:-}" == true && "${GITHUB_EVENT_NAME:-}" == workflow_dispatch &&
  "${GITHUB_REPOSITORY:-}" == ilhaformosa/maverick && "${GITHUB_REF:-}" == refs/heads/main &&
  "${EXPECTED_COMMIT:-}" =~ ^[a-f0-9]{40}$ && "$GITHUB_SHA" == "$EXPECTED_COMMIT" &&
  "$(git rev-parse HEAD)" == "$EXPECTED_COMMIT" ]] || fail revision
[[ "$(uname -sm)" == "Darwin arm64" && "$(sw_vers -productVersion)" == 26.* ]] || fail host
source scripts/validation-budget.sh
: "${MAVERICK_VALIDATION_DEADLINE:?Missing deadline}"
# Even a full job timeout must fit the remaining budget after queueing.
left=$(validation_seconds_left 3600 180)
(( left >= 2280 )) || fail budget

work=$(mktemp -d "$RUNNER_TEMP/swift-extract.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
db="$work/db"
cli="$work/codeql/codeql"
report() { printf '%s\n' "$1" | tee -a "$GITHUB_STEP_SUMMARY"; }
measure() {
  local label=$1 start=$SECONDS result=0
  shift
  echo "Starting $label"
  if [[ "$label" == SwiftPM ]]; then
    # Compare the long gaps seen in the automatic build log. Record
    # first observation only, without publishing compiler output.
    "$@" 2>&1 | tee "$work/log" | {
      local building='' version='' module='' unit='' finished=''
      while IFS= read -r line; do
        case "$line" in
          *"Building for debugging"*) building=${building:-$SECONDS} ;;
          *"Write swift-version"*) version=${version:-$SECONDS} ;;
          *"Emitting module MaverickMenu"*) module=${module:-$SECONDS} ;;
          *"Compiling MaverickMenu "*) unit=${unit:-$SECONDS} ;;
          *"Build complete!"*) finished=${finished:-$SECONDS} ;;
        esac
      done
      report "- First observed seconds from script start (build / version / module / app source / completion) ${building:-?} / ${version:-?} / ${module:-?} / ${unit:-?} / ${finished:-?}"
    } || result=$?
  else
    "$@" >"$work/log" 2>&1 || result=$?
  fi
  report "- $label took $((SECONDS-start)) s (exit $result)"
  if (( result != 0 )); then
    # Surface the error category without build paths or compiler input.
    if grep -qi 'No source code was seen' "$work/log"; then
      report "- No source code was seen"
    elif grep -qiE 'unknown option|unrecognized option|unexpected argument' "$work/log"; then
      report "- Tool argument rejected"
    elif grep -qi 'error:' "$work/log"; then
      report "- Command reported an error"
    fi
  fi
  return "$result"
}

report "### Swift $scope at $GITHUB_SHA"
swift=$(xcrun --find swift)
compiler=$(xcrun --find swiftc)
sdk=$(xcrun --sdk macosx --show-sdk-path)
report "- Image ${ImageVersion:-unknown}, $(xcodebuild -version | head -1), $("$swift" --version | head -1)"
measure "Rosetta" /usr/bin/arch -x86_64 /usr/bin/true
start=$SECONDS
url=https://github.com/github/codeql-action/releases/download/codeql-bundle-v2.27.7
digest=59453313a05f5fb55cb9f81231b1c5dc0503486c7b8de7d4176fce26b3c4d77d
curl -qfsSL --proto '=https' --max-time 180 -o "$work/bundle" \
  "$url/codeql-bundle-swift-osx64.tar.zst" 2>"$work/log" || fail download
printf '%s  %s\n' "$digest" "$work/bundle" | shasum -a 256 -c - >"$work/log" 2>&1 || fail digest
zstd -dc "$work/bundle" 2>"$work/log" | tar -xf - -C "$work" 2>>"$work/log" || fail unpack
"$cli" version --format=terse >"$work/log" 2>&1 || fail version
report "- Download and verify CLI 2.27.7 took $((SECONDS-start)) s (exit 0)"
measure "Initialize" "$cli" database init --language=swift --build-mode=manual --source-root="$PWD" "$db"
trace=("$cli" database trace-command -- "$db")
set -- --product MaverickMenu
if [[ "$scope" == expanded ]]; then set -- --build-tests; fi
status=0
report "- SwiftPM started at ${SECONDS} s"
measure "SwiftPM" "${trace[@]}" "$swift" build --package-path apps/macos \
  --arch arm64 --scratch-path "$work/build" "$@" -Xswiftc -warnings-as-errors || status=1

if [[ "$scope" == expanded ]]; then
  # Compile to objects only. No probe executable, signature or Keychain access.
  object=("${trace[@]}" "$compiler" -sdk "$sdk" -target arm64-apple-macosx14.0 -emit-object -whole-module-optimization)
  measure "Development utility" "${object[@]}" script/DevelopmentApp.swift \
    -o "$work/development.o" || status=1
  measure "Icon utility" "${object[@]}" -parse-as-library \
    apps/macos/Sources/MaverickMenu/Views/BrandMark.swift script/RenderIcon.swift \
    -o "$work/icon.o" || status=1
  printf 'import Foundation\nlet runID = UUID()\n' >"$work/Run.swift"
  measure "Probe status map" "${object[@]}" -parse-as-library -swift-version 6 -D STATUS_MAP_ONLY \
    script/KeychainProbe.swift -o "$work/status.o" || status=1
  for role in ORIGINAL REBUILT; do
    measure "Probe $role" "${object[@]}" -parse-as-library -swift-version 6 -D "$role" \
      "$work/Run.swift" apps/macos/Tests/MaverickMenuTests/RevisionVault.swift \
      script/KeychainProbe.swift -o "$work/$role.o" || status=1
  done
fi
measure "Finalize" "$cli" database finalize "$db"

# Only compare tracked paths. No source contents or generated paths enter logs.
unzip -Z1 "$db/src.zip" >"$work/paths"
git ls-tree -r --name-only "$GITHUB_SHA" | grep -E '\.swift$' >"$work/tracked"
awk -v scope="$scope" -f scripts/swift-coverage.awk "$work/tracked" "$work/paths" |
  tee -a "$GITHUB_STEP_SUMMARY" || status=1
# Compare the same default Swift queries on each database. The job has
# read-only permissions. SARIF, source text and paths stay in the workspace.
measure "Default Swift queries" "$cli" database analyze --threads=0 \
  --format=sarifv2.1.0 --output="$work/analysis.sarif" -- "$db" codeql/swift-queries
summary="$(jq -cer '
  select(.version == "2.1.0" and (.runs | length) > 0)
  | select(all(.runs[]; (.results | type) == "array" and
      all(.invocations[]?; .executionSuccessful != false)))
  | {rules: ([.runs[] | .tool.driver.rules[]?, .tool.extensions[]?.rules[]?] | length),
     results: ([.runs[].results[]] | length)}
  | select(.rules > 0)
' "$work/analysis.sarif")" || fail "invalid query report"
report "- Query summary $summary"
report "- Total script time ${SECONDS} s. No analysis uploaded."
[[ "$(jq -r .results <<<"$summary")" == 0 ]] || fail "review query results"
exit "$status"
