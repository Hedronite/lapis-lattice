#!/usr/bin/env python3
"""Build the pinned libghostty-vt 1.1.0 runtime for desktop packaging.

The output directory is a self-contained runtime tree with the versioned
library, relative symlink chain, upstream LICENSE, and manifest.json. Build
files such as pkg-config and CMake recipes are intentionally never copied.
"""
import argparse
import hashlib
import io
import json
import os
from pathlib import Path, PurePosixPath
import shutil
import subprocess
import sys
import tarfile
import tempfile
import urllib.request

VERSION = "1.1.0"
ZIG_VERSION = "0.17.0"
SOURCE_URL = "https://release.files.ghostty.org/libghostty-vt/1.1.0/libghostty-vt-1.1.0.tar.gz"
SOURCE_SHA256 = "e6bc7f1299b57c74c61fbf8d8a05cc102974d0a848731dae568bb7a362eee570"
DEPS_URL = "https://release.files.ghostty.org/libghostty-vt/1.1.0/libghostty-vt-1.1.0-deps.tar.gz"
DEPS_SHA256 = "a4165a3ad16193a0740eb77d1b1379d43cfd90f42d42a89bf74ce21794eb5ac8"
MAX_DOWNLOAD = 64 * 1024 * 1024


def host_target():
    machine = os.uname().machine if hasattr(os, "uname") else ""
    arch = "aarch64" if machine in ("arm64", "aarch64") else "x86_64"
    if sys.platform == "darwin":
        return f"{arch}-macos"
    if sys.platform.startswith("linux"):
        return f"{arch}-linux-gnu"
    raise ValueError(f"Unsupported host platform for libghostty-vt: {sys.platform}")


def is_macos_target(target):
    return "macos" in target or "darwin" in target


def library_names(target):
    if is_macos_target(target):
        return (
            f"libghostty-vt.{VERSION}.dylib",
            ["libghostty-vt.1.dylib", "libghostty-vt.dylib"],
        )
    return (
        f"libghostty-vt.so.{VERSION}",
        ["libghostty-vt.so.1", "libghostty-vt.so"],
    )


def verify_zig_version(output):
    actual = output.strip()
    if actual != ZIG_VERSION:
        raise ValueError(f"Zig {ZIG_VERSION} is required; found {actual or '<empty>'}")
    return actual


def verify_sha256(data, expected, label):
    actual = hashlib.sha256(data).hexdigest()
    if actual != expected:
        raise ValueError(f"{label} checksum mismatch: expected {expected}, got {actual}")
    return actual


def find_zig(explicit=None):
    if explicit:
        candidate = Path(explicit)
    elif os.environ.get("ZIG"):
        candidate = Path(os.environ["ZIG"])
    else:
        found = shutil.which("zig-0.17.0") or shutil.which("zig")
        if not found:
            raise ValueError("Zig 0.17.0 not found; pass --zig, set ZIG, or install zig-0.17.0")
        candidate = Path(found)
    if not candidate.is_file() or not os.access(candidate, os.X_OK):
        raise ValueError(f"Zig executable not found or not executable: {candidate}")
    candidate = candidate.resolve()
    result = subprocess.run([str(candidate), "version"], capture_output=True, text=True, check=False)
    if result.returncode != 0:
        raise ValueError(f"Zig version probe failed: {result.stderr.strip()}")
    verify_zig_version(result.stdout)
    return candidate


def fetch_checked(url, expected, cache_dir=None, name=None):
    if cache_dir and name:
        cache = Path(cache_dir) / name
        if cache.is_file():
            cached = cache.read_bytes()
            if len(cached) <= MAX_DOWNLOAD and hashlib.sha256(cached).hexdigest() == expected:
                return cached
    request = urllib.request.Request(url, headers={"User-Agent": "lapis-ghostty-vt-runtime/1.0"})
    with urllib.request.urlopen(request, timeout=60) as connection:
        data = connection.read(MAX_DOWNLOAD + 1)
    if len(data) > MAX_DOWNLOAD:
        raise ValueError(f"Download exceeds {MAX_DOWNLOAD} byte budget: {url}")
    verify_sha256(data, expected, url)
    if cache_dir and name:
        cache = Path(cache_dir) / name
        cache.parent.mkdir(parents=True, exist_ok=True)
        temporary = cache.with_name(cache.name + ".tmp")
        temporary.write_bytes(data)
        os.replace(temporary, cache)
    return data


def extract_archive(data, destination):
    with tarfile.open(fileobj=io.BytesIO(data), mode="r:gz") as bundle:
        for member in bundle:
            name = PurePosixPath(member.name)
            if name.is_absolute() or ".." in name.parts:
                raise ValueError(f"Unsafe archive member: {member.name}")
        if hasattr(tarfile, "data_filter"):
            bundle.extractall(destination, filter="data")
        else:
            bundle.extractall(destination)


def build_environment(extract, global_cache):
    environment = os.environ.copy()
    for name in ("GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_COMMON_DIR"):
        environment.pop(name, None)
    environment["GIT_CEILING_DIRECTORIES"] = str(extract)
    environment["ZIG_GLOBAL_CACHE_DIR"] = str(global_cache)
    return environment


def zig_build_command(zig, prefix, deps_dir, target, local_cache):
    return [
        str(zig),
        "build",
        "--prefix",
        str(prefix),
        "--system",
        str(deps_dir),
        "-Doptimize=ReleaseFast",
        "-Dcpu=baseline",
        "-Dstrip=true",
        f"-Dtarget={target}",
        f"-Dlib-version-string={VERSION}",
        "--cache-dir",
        str(local_cache),
    ]


def publish_stage(stage, out_dir):
    shutil.copytree(stage, out_dir, symlinks=True)


def stage_runtime(prefix, license_path, stage, target, include_static, metadata):
    real_name, links = library_names(target)
    installed_lib = Path(prefix) / "lib"
    real_source = installed_lib / real_name
    if not real_source.is_file():
        raise ValueError(f"Built runtime is missing {real_source}")
    stage = Path(stage)
    lib_dest = stage / "lib"
    lib_dest.mkdir(parents=True, exist_ok=True)
    shutil.copy2(real_source, lib_dest / real_name)
    for index, link in enumerate(links):
        link_path = lib_dest / link
        link_target = real_name if index == 0 else links[index - 1]
        os.symlink(link_target, link_path)
    files = [f"lib/{real_name}", "LICENSE"]
    symlinks = {f"lib/{link}": (real_name if i == 0 else links[i - 1]) for i, link in enumerate(links)}
    files.extend(symlinks)
    if include_static:
        archive = installed_lib / "libghostty-vt.a"
        if not archive.is_file():
            raise ValueError(f"Built runtime is missing {archive}")
        shutil.copy2(archive, lib_dest / "libghostty-vt.a")
        files.append("lib/libghostty-vt.a")
    license_dest = stage / "LICENSE"
    license_source = Path(license_path)
    if not license_source.is_file():
        raise ValueError(f"Upstream LICENSE not found: {license_source}")
    shutil.copy2(license_source, license_dest)
    digests = {}
    for relative in files:
        if relative in symlinks:
            continue
        digests[relative] = hashlib.sha256((stage / relative).read_bytes()).hexdigest()
    manifest = {
        "name": "libghostty-vt",
        "version": VERSION,
        "source": {"url": SOURCE_URL, "sha256": SOURCE_SHA256},
        "deps": {"url": DEPS_URL, "sha256": DEPS_SHA256},
        "target": target,
        "zig_version": ZIG_VERSION,
        "static": bool(include_static),
        "files": sorted(files + ["manifest.json"]),
        "symlinks": symlinks,
        "sha256": digests,
    }
    manifest.update(metadata)
    (stage / "manifest.json").write_text(json.dumps(manifest, indent=2, sort_keys=True) + "\n")
    return manifest


def build_runtime(out_dir, cache_dir=None, target=None, include_static=False, zig_arg=None):
    zig = find_zig(zig_arg)
    target = target or host_target()
    out_dir = Path(out_dir).absolute()
    if out_dir.exists() or out_dir.is_symlink():
        raise ValueError(f"Output directory already exists: {out_dir}")
    out_dir.parent.mkdir(parents=True, exist_ok=True)
    download_cache = Path(cache_dir).absolute() / "downloads" if cache_dir else None
    source_data = fetch_checked(SOURCE_URL, SOURCE_SHA256, download_cache, "libghostty-vt-1.1.0.tar.gz")
    deps_data = fetch_checked(DEPS_URL, DEPS_SHA256, download_cache, "libghostty-vt-1.1.0-deps.tar.gz")
    with tempfile.TemporaryDirectory(prefix="ghostty-vt-stage-") as temporary:
        work = Path(temporary)
        extract = work / "extract"
        extract.mkdir()
        extract_archive(source_data, extract)
        extract_archive(deps_data, extract)
        source_dir = extract / f"libghostty-vt-{VERSION}"
        deps_dir = extract / f"libghostty-vt-{VERSION}-deps"
        if not source_dir.is_dir() or not deps_dir.is_dir():
            raise ValueError("Unexpected libghostty-vt archive layout")
        prefix = work / "prefix"
        local_cache = work / "zig-local-cache"
        global_cache = work / "zig-global-cache"
        local_cache.mkdir()
        global_cache.mkdir()
        command = zig_build_command(zig, prefix, deps_dir, target, local_cache)
        environment = build_environment(extract, global_cache)
        result = subprocess.run(command, cwd=source_dir, env=environment, capture_output=True, text=True)
        if result.returncode != 0:
            raise ValueError(f"zig build failed ({result.returncode}): {result.stderr[-2000:]}")
        stage = work / "runtime"
        stage.mkdir()
        manifest = stage_runtime(prefix, source_dir / "LICENSE", stage, target, include_static, {})
        publish_stage(stage, out_dir)
    return manifest


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out-dir", required=True, type=Path)
    parser.add_argument("--cache-dir", type=Path)
    parser.add_argument("--target", default=None)
    parser.add_argument("--static", action="store_true")
    parser.add_argument("--zig", default=None)
    args = parser.parse_args(argv)
    try:
        manifest = build_runtime(args.out_dir, args.cache_dir, args.target, args.static, args.zig)
    except (OSError, ValueError, tarfile.TarError, subprocess.SubprocessError) as error:
        parser.exit(1, f"ghostty-vt-runtime: {error}\n")
    print(json.dumps(manifest, indent=2, sort_keys=True))


if __name__ == "__main__":
    main()
