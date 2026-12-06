# Reborn app badge comparison

The [host reference fixture](../../../../tools/check_reborn_app_badges_c.py)
compiled the unmodified pinned Reborn app-history module at b6d3535. It
checked first scan, an unchanged launch, independent device tables,
sort-only versus genuine updates, incomplete scans, and identical versus
unrelated upload payloads. Rust's host tests cover the same policy and
the options toggle, including the list and grid badge rendering paths.

In headless Dolphin, a private SD fixture contained three installed apps.
One app, Amber, had an intentionally stale history entry; the other two
were unrecorded. Turning **App badges** on produced one Updated and two
New labels. The launch test selected Amber and recorded current file
stamps in the SD image before handing off. A fresh Dolphin profile using
the same image then showed no Updated badge and still showed two New
badges. See the [event results](result.json).

The standalone DOL needed the option enabled for each run because it
does not have the installed channel's writable NAND settings directory.
No physical Wii, media hotplug, or Wiiload wire attribution is claimed
by this run.
