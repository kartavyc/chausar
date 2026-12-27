# Add a web tool from a plugin file

1. As the workspace owner, open **Marketplace → Import plugin** or **Connections → Tool servers → Import plugin**. Choose or drop one OpenBot-style `plugin.json` file up to 128 KB.
2. Match the full address to the provider’s website. Check the workspace name. Chausar identifies the tool by its actual host, since a file can use any product name or logo. Use **Choose another file** or close the review if anything looks wrong.
3. Choose browser sign-in if the service offers it. For a key, use only a key issued by that provider for that exact destination. Enter it in the private field. Never put a key in the file or its web address.
4. Choose **Add to workspace**. This saves the address on the Chausar server for that workspace and stores private values in its vault. A repeated import opens the existing tool without changing accounts or permissions.
5. On the tool’s page, choose **Sign in** if required, then **Check** to see what it provides. A server may require an account, a subscription, an administrator or a registered app. Some services offer public tools before sign-in. A list of tools alone does not prove account access.

Adding a tool does not start a task or give blanket permission to run it. Review each tool’s permissions in Connections. Using a tool can send data to that provider. A chat connection does not set up automatic inbox or calendar sync.

## What is read

The file is read on this device. The importer accepts one supported public HTTPS setup. It ignores examples, logos, suggested sign-in links and other display information. It rejects local programs, private or unsupported address formats, bundled skills, multiple apps, embedded header values and unsupported sign-in instructions. For a local program use the existing manual setup only after independently checking the program and the access it needs.

## Offline compatibility check

With Node 22.6 or newer, from the Chausar repository, supply the plugins directory in your own local checkout. The final two numbers are optional assertions for total folders and supported setups.

```sh
node --experimental-strip-types scripts/check-plugin-files.mjs /path/to/openbot/marketplace/plugin-catalog/plugins 269 259
```

The check reads manifests without installing tools, running commands from files or contacting providers. It prints counts only. At OpenBot revision `686e46b3b180e8599d558ef58b52c6fbd9721053`, the importer recognised 259 web setups from 269 folders. Of those, 234 described browser sign-in, seven described key access, five offered either and 13 declared no method. Nine local programs and one local web server were excluded. This measures whether Chausar can read those files. It does not verify provider availability, account access, billing or successful tool calls. No upstream catalog is bundled.
