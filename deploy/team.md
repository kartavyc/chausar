# Two people and Chausar

Use a separate administrator login to manage the server. Sign in as a member for everyday work. A member can use the shared team chat and their own chats. The administrator can read **all** workspaces, including both personal spaces. Anybody who can administer the underlying server can also access its data.

## Prepare a fresh Linux server

The two archives are for Linux servers. Choose x86_64 or aarch64 to match `uname -m`. Check the downloaded archive against the SHA256SUMS supplied separately with it. Extract it into a new directory. Read `install.sh` and `chausar.service` and check that the install locations and port are free. An existing Chausar server uses the upgrade instructions in README.md instead.

From the extracted directory on a **new** server with systemd, run

```sh
sha256sum -c files.sha256
sudo sh install.sh install "$PWD"
sudo -u chausar /opt/chausar/bin/chausar --home /var/lib/chausar pair --role owner --name 'Administrator' --minutes 5
```

The service listens on the server itself at 127.0.0.1 port 4680. For first setup, use an SSH tunnel from your own computer. Substitute your server name in this command.

```sh
ssh -N -L 4690:127.0.0.1:4680 me@my-server
```

Visit http://127.0.0.1:4690 in a dedicated browser profile and enter the administrator code. Keep this code private. Connect an AI provider on this server. A sign-in on another computer does not give this server access to that account. If you plan to run creative work here, install the required media tools for Linux and check them from this server. Mac helper programs are not included.

## Invite both members

1. Open **Settings → Phones and computers → Set up two people**. Narrow any existing blanket workspace access first. Wait for previously issued unrestricted sign-in codes to expire.
2. Enter the two names and a new shared workspace name. Choose **Create spaces and codes**. Keep the setup window open while both members join. If setup is interrupted, use its retry button in the same window.
3. Give each member only their own five-minute, single-use code. Each should open the server on a separate device or browser profile and enter their code. A second login in the same browser profile replaces the first. The administrator profile should stay separate.
4. In the workspace picker, each member should see exactly two workspaces. Open **Team chat** in the shared one. For a personal conversation, first switch to the workspace named for that member. **All** chats in a shared workspace are shared, even when only one agent replies.
5. Use the chat audience control to check who has access. Revoke a lost or retired device from the administrator profile. A replacement device must be granted only the same two workspaces.

## Choose how both people reach it

- Each person can use their own SSH tunnel where they have appropriate access. Their browser opens the loopback address on their own computer.
- A private Tailscale network can serve the loopback service over HTTPS. Limit access to the two members and administrator. Add the exact host and HTTPS origin to the service.
- For an HTTPS domain, use a reverse proxy to the loopback service. Set the exact permitted host and HTTPS origin. Keep port 4680 private.

See the examples in [README.md](README.md). Do not reuse the administrator code for members or copy an existing operator’s provider credentials into a shared workspace.

## Check availability

For an independent service page, maintenance windows and optional outage alerts, see [Service status](status.md). The monitor stays off until you run it.
