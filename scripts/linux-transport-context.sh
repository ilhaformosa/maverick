#!/usr/bin/env bash
# Host-wide observations for a manual comparison or an installed profile.
# Keep process names, cgroup paths and network endpoints out of the log.
set -euo pipefail
export LC_ALL=C

if [[ -r /proc/net/snmp ]]; then
  awk '$1=="Udp:" && $2=="InDatagrams" {for(i=2;i<=NF;i++)name[i]=$i; next}
       $1=="Udp:" {for(i=2;i<=NF;i++)if(name[i]~/^(InErrors|RcvbufErrors|SndbufErrors|MemErrors)$/)print "udp_" name[i],$i}' /proc/net/snmp
fi
for kind in cpu memory io; do
  if [[ -r /proc/pressure/$kind ]]; then
    awk -v k="$kind" '$1=="some"{print k,$NF}' "/proc/pressure/$kind"
  fi
done
# Report only numeric cgroup v2 counters. The group path can identify the host.
group=/sys/fs/cgroup
if [[ -r /proc/self/cgroup ]]; then
  rel=$(awk -F: '$1=="0"{print $3}' /proc/self/cgroup)
  if [[ "$rel" == /* && "$rel" != *..* && -r "$group$rel/cpu.stat" ]]; then group+="$rel"; fi
fi
if [[ -r "$group/cpu.max" ]]; then
  awk '{print "cpu_limit", $1, $2}' "$group/cpu.max"
fi
if [[ -r "$group/cpu.stat" ]]; then
  awk '$1=="nr_throttled" || $1=="throttled_usec"{print $1, $2}' "$group/cpu.stat"
fi
