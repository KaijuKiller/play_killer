# Security policy

## Supported versions

Security fixes go into the newest release. Please check that a problem still happens with the
[latest release](https://github.com/KaijuKiller/play_killer/releases/latest) before reporting it.

## Reporting a vulnerability

Please **don't open a public issue** for a security problem. Report it privately instead:
open the repository's **Security** tab and choose **Report a vulnerability**
([direct link](https://github.com/KaijuKiller/play_killer/security/advisories/new)).

Include what you found, the play_killer version, your distribution, and the steps or files
needed to reproduce it. You should get an answer within a week. Once a fix is released, the
report is published as a security advisory, with credit to you unless you'd rather not.

## Scope

In scope: play_killer itself and the files in its releases, for example:

- files written or deleted outside the places play_killer should touch (archive extraction,
  mod installs and removals, save backups and restores, prefix and runner removal);
- commands run in a way a crafted library, game entry, mod archive or downloaded file could
  take over;
- downloads (Proton/Wine builds, covers, the update check) that could be redirected or
  replaced without being noticed;
- the in-game remapping helper, the udev rule and the packages' install scripts.

Not in scope:

- **Windows programs themselves.** Wine and Proton aren't sandboxes: a Windows program started
  through them can read and change your files like any program you run. Only run programs you
  trust.
- Problems in Wine, Proton, GE-Proton, DXVK, SDL or other projects play_killer uses or
  includes; please report those to those projects. (If play_killer ships an affected version,
  for example in the offline version, telling us is welcome too.)
