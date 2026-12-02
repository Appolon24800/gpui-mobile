# Emulator access on the Ubuntu VM, 2026-12-02

`/dev/kvm` carries the `uaccess` tag (`/usr/lib/udev/rules.d/70-uaccess.rules`), so udev
rewrites the node's ACL on every event it processes and keeps only the users of active
local sessions. A session-less agent session has none, which is why the `u:appolon:rw`
entry granted with `setfacl` disappeared twice (`stat /dev/kvm`: Birth 2026-11-28, so the
node was never re-created; its change time moved to 01:15:52 and to 07:20:50, the second
one right after an emulator opened the device).

The fix that holds gives the user's own group the device and takes it out of `uaccess`:

```sh
sudo tee /etc/udev/rules.d/99-kvm-appolon.rules >/dev/null <<'EOF'
ACTION=="add|change", KERNEL=="kvm", GROUP="appolon", TAG-="uaccess", RUN+="/usr/bin/setfacl -m g:kvm:rw /dev/kvm"
EOF
sudo udevadm control --reload && sudo udevadm trigger --name-match=kvm
getfacl -cp /dev/kvm
```

Observed at 07:24 CET: `crw-rw----+ 1 root appolon` with `group:kvm:rw-`, and
`python3 -c 'import os; os.close(os.open("/dev/kvm", os.O_RDWR))'` succeeded from a shell
whose groups do not include `kvm`. Every process of `appolon`, the T3 device hub included,
now opens the device through the group, whatever udev does to the ACL.

The emulator on this VM renders in software (`vulkan_mode_selected: lavapipe
gles_mode_selected: swangle`, "Your GPU drivers may have a bug"), so frame times say
something about pacing and nothing about GPU cost. Absolute numbers need a device.
