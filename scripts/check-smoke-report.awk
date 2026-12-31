# Both callers use LC_ALL=C and a bounded output file. Account for every
# newline so an unterminated tail cannot pass as a complete report.
BEGIN {
  FS = ":"
  expected["wrong_credential_rejected"] = "PASS"
  expected["correct_credential_roundtrip"] = "PASS"
  if (route == "h2" || route == "h3") {
    expected["carrier"] = route
    expected["udp_session_roundtrip"] = "PASS"
  } else if (route != "legacy") invalid = 1
}
{
  received += length($0) + 1
  if (/: FAIL$/) invalid = 1
  # Older releases also print timings. Only verdicts and the selected
  # carrier need matching, independent of their position in the report.
  if ($1 in expected) {
    if (++seen[$1] != 1 || $0 != ($1 ": " expected[$1])) invalid = 1
  }
}
END {
  if (invalid || received != bytes) exit 1
  for (key in expected) if (seen[key] != 1) exit 1
}
