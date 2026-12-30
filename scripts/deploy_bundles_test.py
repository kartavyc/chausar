"""Compare deployment templates to the static image without starting services."""
import json
import pathlib
import subprocess

ROOT = pathlib.Path(__file__).resolve().parent.parent
DEPLOY = ROOT / "deploy"


def yaml(path):
    # Use the platform's safe YAML decoder. No package installation.
    return json.loads(subprocess.check_output(
        ["ruby", "-ryaml", "-rjson", "-e", "puts JSON.generate(YAML.safe_load(STDIN.read))"],
        input=path.read_bytes(),
    ))


def main():
    image = (DEPLOY / "Containerfile").read_text()
    checks = ["CMD", "/chausar", "--home", "/data", "call", "system.health"]
    assert json.dumps(checks[1:]) in image and "EXPOSE 4680" in image
    paths = {"/data", "/.chausar-marks"}
    compose = yaml(DEPLOY / "docker-compose.yml")["services"]["chausar"]
    assert compose["ports"] == ["127.0.0.1:4680:4680"]
    assert {v["target"] for v in compose["volumes"]} == paths
    assert all(v["bind"]["create_host_path"] is False for v in compose["volumes"])
    assert "seccomp=./chausar-seccomp.json" in compose["security_opt"]
    assert json.loads((DEPLOY / "chausar-seccomp.json").read_text())["defaultAction"] == "SCMP_ACT_ERRNO"
    assert "apparmor=chausar-engine" in compose["security_opt"]
    assert "profile chausar-engine " in (DEPLOY / "chausar.apparmor").read_text()
    umbrel = yaml(DEPLOY / "umbrel/docker-compose.yml")["services"]
    assert umbrel["app_proxy"]["environment"]["APP_PORT"] == yaml(DEPLOY / "umbrel/umbrel-app.yml")["port"] == 4680
    assert "ports" not in umbrel["server"]
    assert {v.rsplit(":", 1)[1] for v in umbrel["server"]["volumes"]} == paths
    for service in (compose, umbrel["server"]):
        assert service["cap_drop"] == ["ALL"] and service["read_only"]
        assert service["image"] == "chausar:local" and service["pull_policy"] == "never"
        assert "no-new-privileges:true" in service["security_opt"]
    ecs = json.loads((DEPLOY / "aws-ecs/task-definition.json").read_text())
    container, = ecs["containerDefinitions"]
    assert container["readonlyRootFilesystem"] and container["healthCheck"]["command"] == checks
    assert container["portMappings"][0]["containerPort"] == 4680
    assert {v["containerPath"] for v in container["mountPoints"]} == paths
    assert all("host" in volume for volume in ecs["volumes"])
    assert "EC2" in ecs["requiresCompatibilities"] and ecs["placementConstraints"]
    assert "import ./deploy/nix" in (ROOT / "flake.nix").read_text()
    print("Offline container template checks passed")


if __name__ == "__main__":
    main()
