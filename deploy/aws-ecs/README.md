# Chausar on one ECS container instance

This is a task definition template for the static Linux image in [Containerfile](../Containerfile). Use one dedicated EC2 instance with encrypted local block storage. The engine uses SQLite with write-ahead logging. Keep both state directories on that host. Do not share the live database over EFS or run a second writer.

1. Follow the [image build](../docker.md) for the instance architecture, push your reviewed image to your own private registry and substitute the image digest and execution role ARN in the template. Grant the execution role image pull access only.
2. Set the custom ECS attribute `chausar` to `primary` on that instance alone. Prepare private directories `/srv/chausar/data` and `/srv/chausar/marks` owned by 1000:1000, mode 0700, on the encrypted volume. Ensure that volume is mounted before starting the ECS agent.
3. Give the task a private subnet, no public IP and a security group permitting inbound TCP 4680 only from your trusted HTTPS proxy. Forward WebSocket upgrades and keep host administration on the instance. Pair a separate device for everyday access.
4. Register the edited task definition. Set desired count 1, minimum healthy percentage 0 and maximum percentage 100. Drain work, back up state and stop the previous task before replacing it. Check task health, a paired chat and a restore in isolation before enabling outside access.

The template has no AWS credentials or task IAM grant. Choose the host and proxy configuration before deploying. No image or cloud resources are provisioned by the repository checks.
