# Provision members with SCIM

Provisioning is optional and off by default. A directory manages a roster on one server. It cannot sign anyone in, pair a device, assign roles or choose workspaces. Email accounts are independent. Company sign-in through an identity provider is not implemented.

1. On the server computer, as the local owner, open **Settings → Phones and computers → Company directories → Connect a directory**. Give it a unique name and choose one active business workspace. Each directory has its own users and token, even when two directories share a workspace.
2. Configure the directory client with the server’s direct HTTPS address plus `/scim/v2` and the bearer token shown once. Use Chausar’s TLS listener for remote access. Only direct loopback accepts HTTP for local testing. Relays and forwarded plain HTTP are refused. Keep authorization headers and query strings out of logs. **Replace token** invalidates the old token immediately and preserves current members.
3. Send Users from the directory. Expand its row, verify the intended person and external ID independently, then choose **Pair a device**. Give the device a label visible to coworkers. Share the single-use, five-minute code privately. Anyone with the code can redeem it. Repeat for each device. Each receives member access only to the selected workspace. Existing devices with matching names or addresses remain unrelated.
4. Disable or delete a user to cancel their pending codes and revoke all their bound devices. Re-enabling requires fresh pairing. **Disconnect** deletes that directory’s roster and token and ends all its grants. A detected backup restore retires restored directories. Review **Access history** for recent changes.

## Users protocol

Send `Authorization: Bearer <token>` and JSON (`application/scim+json`, up to 64 KiB). The server supports up to 1,000 users per directory.

- `GET /Users` supports `filter=userName eq "sam@example.test"` (URL-encoded), `startIndex` and `count` (up to 100). `GET /Users/{id}` reads one user.
- `POST /Users` requires `userName`, accepts `externalId` and defaults `active` to true. Duplicate names or external IDs within the directory return 409. Other profile attributes are ignored. The server assigns the ID.
- `PUT /Users/{id}` accepts `{"active":false}`. `PATCH /Users/{id}` accepts one change such as `{"Operations":[{"op":"Replace","path":"active","value":false}]}`. Boolean strings also work. IDs and names are immutable. Use `DELETE /Users/{id}` and provision again to replace an identity.

Groups, discovery, single sign-on and automated device enrollment are outside this subset. The loopback fixtures run with `cargo test -p chausar-server --test devices scim::`.
