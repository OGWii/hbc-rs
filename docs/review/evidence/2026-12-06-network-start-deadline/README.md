# Bounded IOS network startup

Pinned Reborn uses one 30-second budget for accepted asynchronous network
initialization attempts. Rust now uses one timebase deadline including
transient-result retries and poll sleeps. A pending request is not torn down
synchronously: HBC asks the SDK to cancel cooperatively and does not allow
another initialization or claim network resources are released until the
outstanding initializer relinquishes ownership.

The [guarded Dolphin probe](result.json) ran the production wait policy on
PowerPC against synthetic IOS statuses and a controlled clock. It checked
a permanently busy accepted request, an EAGAIN retry across timebase
rollover, and cancellation while ownership is still pending. Host tests
also cover terminal results and the submission cap. The SDK's nonblocking
entry-lock cancellation test passed separately.

No probe forced a stall in real IOS or exercised a live Wiiload TCP
connection. A stuck IOS service may still require recovery outside HBC.
Normal C and Rust attempts that succeed proceed to socket setup as before.

To reproduce, build the guarded PowerPC `emulator-acceptance` ELF and
pass it to `tools/verify_network_start_deadline.py` with a headless Dolphin
binary, the SDK checkout, and a fresh output directory. The probe does
not contact a Wii or issue an IOS network request.
