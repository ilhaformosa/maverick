# Compare a tracked path list to a CodeQL source archive listing. The
# archive may contain a build-root prefix. Match whole path components.
FILENAME == ARGV[1] {
  path[++n]=$0
  tracked[$0]=1
  next
}
{
  name=$0
  do {
    if (name in tracked) {
      seen[name]=1
      break
    }
    separator=index(name, "/")
    name=substr(name, separator+1)
  } while (separator)
}
END {
  if (scope!="menu" && scope!="expanded") exit 2
  for (i=1; i<=n; i++) {
    name=path[i]
    require_file=(scope=="expanded" || name ~ /^apps\/macos\/Sources\// || name=="apps/macos/Package.swift")
    required+=require_file
    if (name in seen) included++
    else {
      print "Absent from Swift archive: " name
      missing+=require_file
    }
  }
  print "Required Swift paths in archive: " required-missing "/" required
  print "Swift archive coverage: " included+0 "/" n
  if (!required || missing) exit 1
}
