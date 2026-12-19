# Transport measurements across the 1.6 series

All tests used loopback. Platform jobs, development builds and installed
packages have different controls. Use [local validation](LOCAL_VALIDATION.md#transport-efficiency-in-160)
for the individual runs and recovery records.

## 1.6.0

The H2 server combined ready HTTP/2 output before TLS writes. During a
1 GiB browser-profile download, counted encrypted socket writes fell from
68,305 to 8,759. Upload writes at the target fell from 16,425 to 4,259.
Most response data still passed through a reassembly buffer. Separate
timing runs without instrumentation were needed to judge throughput.

Allowing too much continuous reading delayed other requests.
[Short-request comparisons](LOCAL_VALIDATION.md#scheduling-for-h2-requests-alongside-a-busy-file-transfer)
led to a smaller read budget. During the first combined acceptance, H2
cost 3.81 ms/MiB. A later run under another load cannot attribute an
increase to a code change. See [the first combined run](LOCAL_VALIDATION.md#combined-results-before-the-first-160-merge).

H3 pacing, path size discovery and client bursts were independent issues.
See the [path repair](LOCAL_VALIDATION.md#path-size-changes-during-discovery),
[late sends](LOCAL_VALIDATION.md#a-late-sender-at-the-socks-ingress-queue)
and [published packages](LOCAL_VALIDATION.md#published-160-packages).

## UDP replies

The 1.6.1 work followed a reply through the server, QUIC and the local
application. A client that had not been reading could lose a burst
between the transport and the local socket. Queues remained bounded.
See [native reply delivery](LOCAL_VALIDATION.md#native-udp-reply-delivery-in-161)
and [counter interpretation](LOCAL_VALIDATION.md#interpreting-failed-shared-runner-comparisons).

## Pressure senders

Each pressure client has a fixed test traffic budget. The test keeps
measured sender gaps, target receipts and application receipts separate.
A long pause in the sender must remain visible even if it later catches
up. See [four-client senders](LOCAL_VALIDATION.md#four-client-test-senders).

<a id="stable-161"></a>
## 1.6.1 packages

The [release comparison](LOCAL_VALIDATION.md#published-161-packages)
includes cases with one and four clients. Both endpoints need the upgrade
to cover the complete path. Native UDP remains best effort.

## UDP feedback

The subsequent upload study found loss between a busy client and
the server. Counters at the local and remote sockets, along with QUIC
observations, determined where to investigate. A faster sender did
not guarantee delivery. See [the upload study](LOCAL_VALIDATION.md#macos-h3-uploads-in-162).

## Upload acceptance

A 320 KiB client budget on fast macOS paths limited sustained bursts.
In the local comparison, the application received 59,990 of 60,000
replies with 1.6.1 and all 60,000 with 1.6.2. Some short requests took
longer. See [the conditions and limits](LOCAL_VALIDATION.md#acceptance-of-the-320-kib-client).

<a id="stable-162"></a>
## 1.6.2 packages

The [installation and restore checks](LOCAL_VALIDATION.md#published-162-packages)
covered 17 earlier releases on each platform. A same-version pressure
drill included 1,000 replies after a 165.99 ms sender gap. H3 upload
rates went in opposite directions at 256 MiB and 1 GiB. The
[1.7.0 comparison](TRANSPORT_1_7.md) uses the actual 1.6.2 executable
as the control.
