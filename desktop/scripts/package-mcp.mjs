import { copyFile, mkdir, rm } from "node:fs/promises";
import { spawnSync } from "node:child_process";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const desktopDirectory = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const repositoryDirectory = resolve(desktopDirectory, "..");
const binaryStem = "global-eod-incident-system-mcp";
const binaryName = `${binaryStem}${process.platform === "win32" ? ".exe" : ""}`;
const resourceDirectory = join(desktopDirectory, "src-tauri", "resources");
const outputPath = join(repositoryDirectory, "target", "release", binaryName);
const packagedPath = join(resourceDirectory, binaryName);

const build = spawnSync(
  "cargo",
  [
    "build",
    "--locked",
    "--release",
    "--manifest-path",
    join(repositoryDirectory, "Cargo.toml"),
    "--bin",
    binaryStem,
  ],
  { cwd: repositoryDirectory, stdio: "inherit" },
);

if (build.error) throw build.error;
if (build.status !== 0) {
  throw new Error(`Building the MCP server failed with exit code ${build.status}.`);
}

await mkdir(resourceDirectory, { recursive: true });
for (const name of [binaryStem, `${binaryStem}.exe`]) {
  await rm(join(resourceDirectory, name), { force: true });
}
await copyFile(outputPath, packagedPath);
console.log(`Packaged MCP server resource: ${packagedPath}`);
