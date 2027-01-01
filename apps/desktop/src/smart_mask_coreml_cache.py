"""Private single-entry cache for verified CoreML compiled models (macOS).

The caller must keep the lease alive until its ORT session is destroyed.
No model provider changes or automatic inference retries are performed here.
"""
from __future__ import annotations

import hashlib
import json
import os
import platform
import shutil
import stat
from pathlib import Path

try:
    import fcntl
except ImportError:  # The module can be imported on Windows, but not acquired.
    fcntl = None

SCHEMA = 1
MAX_FILES = 256
MAX_DIRS = 256
MAX_BYTES = 256 * 1024 * 1024
MAX_MANIFEST = 512 * 1024
MAX_DEPTH = 16
SCAN_DELETE_LIMIT = 4096
COMPILED = "compiled"
MANIFEST = "manifest.json"
PART = "manifest.part"
LOCK = "lease.lock"
CHUNK = 1024 * 1024


class UnsafeCache(RuntimeError):
    """An unexpected file type, identity, permission, or cache layout."""


class CacheLimit(RuntimeError):
    """The dedicated cache exceeded its budget."""


class InvalidManifest(RuntimeError):
    """Ordinary manifest bytes are malformed or stale."""


def default_root() -> Path:
    """App-controlled location; do not accept an arbitrary environment path."""
    return Path.home() / "Library" / "Caches" / "NefKon" / "SmartMask"


def make_key(original_sha: str, selected_sha: str | None, ort_version: str,
             provider_options: dict[str, str], worker_version: str) -> dict:
    """Include both model identities and every material compiler option."""
    for digest in (original_sha, selected_sha):
        if digest is not None and (len(digest) != 64 or
                                   any(c not in "0123456789abcdef" for c in digest)):
            raise ValueError("invalid model SHA")
    return dict(
        schema=SCHEMA,
        original_sha256=original_sha,
        selected_sha256=selected_sha,
        ort_version=ort_version,
        os=platform.platform(),
        architecture=platform.machine(),
        provider="CoreMLExecutionProvider",
        options=dict(provider_options),
        worker_version=worker_version,
    )


def _canonical(value) -> bytes:
    data = json.dumps(value, sort_keys=True, separators=(",", ":"), ensure_ascii=True,
                      allow_nan=False).encode("utf-8")
    if len(data) > MAX_MANIFEST:
        raise CacheLimit("cache manifest too large")
    return data


def _owned(st) -> bool:
    return st.st_uid == os.getuid()


def _regular(st) -> bool:
    return (stat.S_ISREG(st.st_mode) and _owned(st) and st.st_nlink == 1
            and not (st.st_mode & 0o022))


def _directory(st) -> bool:
    return stat.S_ISDIR(st.st_mode) and _owned(st) and not (st.st_mode & 0o022)


def _private_directory(st) -> bool:
    return _directory(st) and stat.S_IMODE(st.st_mode) == 0o700


def _identity(st):
    return (st.st_dev, st.st_ino, st.st_uid, st.st_mode, st.st_size, st.st_mtime_ns,
            st.st_ctime_ns, st.st_nlink)


def _lstat(fd, name):
    try:
        return os.stat(name, dir_fd=fd, follow_symlinks=False)
    except FileNotFoundError:
        return None


def _open_directory(path, *, dir_fd=None):
    return os.open(path, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW | os.O_CLOEXEC,
                   dir_fd=dir_fd)


def _mkdir_private(name, fd):
    """Make an exactly-0700 directory without following a link."""
    os.mkdir(name, mode=0o700, dir_fd=fd)
    newfd = _open_directory(name, dir_fd=fd)
    try:
        if not _directory(os.fstat(newfd)):
            raise UnsafeCache("unsafe newly created cache directory")
        os.fchmod(newfd, 0o700)
    finally:
        os.close(newfd)


def _root_open(root: Path) -> tuple[Path, int]:
    if not root.is_absolute() or root == root.parent or ".." in root.parts:
        raise UnsafeCache("cache root must be a dedicated absolute directory")
    # Production ancestors below the account home must not be redirected.
    if root == default_root():
        home = Path.home().resolve(strict=True)
        for relative in ("Library", "Library/Caches", "Library/Caches/NefKon"):
            component = home / relative
            if component.is_symlink():
                raise UnsafeCache("redirected production cache ancestor")
    # The immediate parent must be an ordinary owned directory. The default
    # NefKon application parent may need creation under Apple's existing Caches.
    parent = root.parent
    if not parent.exists() and not parent.is_symlink():
        base_fd = _open_directory(parent.parent)
        try:
            if not _directory(os.fstat(base_fd)):
                raise UnsafeCache("unsafe cache ancestor")
            try:
                _mkdir_private(parent.name, base_fd)
            except FileExistsError:
                pass
        finally:
            os.close(base_fd)
    if parent.is_symlink():
        raise UnsafeCache("redirected cache parent")
    parent = parent.resolve(strict=True)
    parent_fd = _open_directory(parent)
    try:
        if not _directory(os.fstat(parent_fd)):
            raise UnsafeCache("unsafe cache parent")
        st = _lstat(parent_fd, root.name)
        if st is None:
            try:
                _mkdir_private(root.name, parent_fd)
            except FileExistsError:
                pass
            st = _lstat(parent_fd, root.name)
        if st is None or not _private_directory(st):
            raise UnsafeCache("cache root must be owned mode 0700")
        root_fd = _open_directory(root.name, dir_fd=parent_fd)
        if _identity(os.fstat(root_fd)) != _identity(st):
            os.close(root_fd)
            raise UnsafeCache("cache root changed")
        return parent / root.name, root_fd
    finally:
        os.close(parent_fd)


def _open_lock(root_fd):
    flags = os.O_RDWR | os.O_CREAT | os.O_NOFOLLOW | os.O_CLOEXEC
    fd = os.open(LOCK, flags, mode=0o600, dir_fd=root_fd)
    try:
        if not _regular(os.fstat(fd)) or stat.S_IMODE(os.fstat(fd).st_mode) != 0o600:
            raise UnsafeCache("unsafe cache lock")
        fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
        current = _lstat(root_fd, LOCK)
        if current is None or _identity(os.fstat(fd)) != _identity(current):
            raise UnsafeCache("cache lock changed")
        return fd
    except BaseException:
        os.close(fd)
        raise


def _safe_unlink(root_fd, name):
    st = _lstat(root_fd, name)
    if st is not None:
        if not _regular(st):
            raise UnsafeCache("unsafe cache manifest file")
        os.unlink(name, dir_fd=root_fd)


def _file_sha(fd, name, before, check):
    f = os.open(name, os.O_RDONLY | os.O_NOFOLLOW | os.O_CLOEXEC, dir_fd=fd)
    try:
        if not _regular(os.fstat(f)) or _identity(os.fstat(f)) != _identity(before):
            raise UnsafeCache("cache file changed before hashing")
        digest = hashlib.sha256()
        count = 0
        while True:
            check()
            data = os.read(f, CHUNK)
            if not data:
                break
            count += len(data)
            if count > before.st_size:
                raise UnsafeCache("cache file grew while hashing")
            digest.update(data)
        after = os.fstat(f)
        if count != before.st_size or _identity(after) != _identity(before):
            raise UnsafeCache("cache file changed while hashing")
        return digest.hexdigest()
    finally:
        os.close(f)


def _inventory(root_fd, check, *, hash_files=True, enforce_cap=True):
    """Descriptor-relative no-follow traversal; reject links and foreign files.

    Cleanup uses a separate bounded structural traversal with no hashing.
    """
    initial = _lstat(root_fd, COMPILED)
    if initial is None or not _private_directory(initial):
        raise UnsafeCache("invalid compiled cache root")
    compiled_fd = _open_directory(COMPILED, dir_fd=root_fd)
    files, directories = [], []
    size = entries = 0
    device = initial.st_dev

    def walk(fd, prefix, depth):
        nonlocal size, entries
        if depth > MAX_DEPTH:
            raise UnsafeCache("cache tree too deep")
        with os.scandir(fd) as scan:
            for entry in scan:
                check()
                entries += 1
                if entries > SCAN_DELETE_LIMIT:
                    raise UnsafeCache("cache tree exceeds safe traversal bound")
                name = entry.name
                if name in ("", ".", "..") or "/" in name or "\\" in name:
                    raise UnsafeCache("invalid cache entry name")
                relative = f"{prefix}/{name}" if prefix else name
                before = os.stat(name, dir_fd=fd, follow_symlinks=False)
                if before.st_dev != device:
                    raise UnsafeCache("cache entry on another filesystem")
                if _directory(before):
                    directories.append(relative)
                    if enforce_cap and len(directories) > MAX_DIRS:
                        raise CacheLimit("too many cache directories")
                    child = _open_directory(name, dir_fd=fd)
                    try:
                        if _identity(os.fstat(child)) != _identity(before):
                            raise UnsafeCache("cache directory changed")
                        walk(child, relative, depth + 1)
                    finally:
                        os.close(child)
                elif _regular(before):
                    size += before.st_size
                    if enforce_cap and (len(files) >= MAX_FILES or size > MAX_BYTES):
                        raise CacheLimit("compiled cache exceeds file/byte budget")
                    digest = _file_sha(fd, name, before, check) if hash_files else None
                    files.append([relative, before.st_size, digest])
                else:
                    raise UnsafeCache("cache contains a link, special or foreign file")

    try:
        if _identity(os.fstat(compiled_fd)) != _identity(initial):
            raise UnsafeCache("compiled cache root changed")
        walk(compiled_fd, "", 0)
        after = os.fstat(compiled_fd)
        current = _lstat(root_fd, COMPILED)
        if current is None or _identity(after) != _identity(initial) or _identity(current) != _identity(initial):
            raise UnsafeCache("compiled cache root changed during traversal")
        return dict(files=sorted(files), directories=sorted(directories), bytes=size)
    finally:
        os.close(compiled_fd)


def _read_manifest(root_fd):
    st = _lstat(root_fd, MANIFEST)
    if st is None:
        return None
    if not _regular(st) or stat.S_IMODE(st.st_mode) != 0o600:
        raise UnsafeCache("unsafe manifest")
    if st.st_size > MAX_MANIFEST:
        raise InvalidManifest("oversized cache manifest")
    fd = os.open(MANIFEST, os.O_RDONLY | os.O_NOFOLLOW | os.O_CLOEXEC, dir_fd=root_fd)
    try:
        if _identity(os.fstat(fd)) != _identity(st):
            raise UnsafeCache("manifest changed")
        with os.fdopen(fd, "rb", closefd=False) as file:
            data = file.read(MAX_MANIFEST + 1)
        if len(data) != st.st_size or _identity(os.fstat(fd)) != _identity(st):
            raise UnsafeCache("manifest changed while reading")
        try:
            return json.loads(data)
        except (UnicodeError, json.JSONDecodeError, RecursionError) as exc:
            raise InvalidManifest("invalid cache manifest") from exc
    finally:
        os.close(fd)


def _write_manifest(root_fd, value):
    data = _canonical(value)
    _safe_unlink(root_fd, PART)
    fd = os.open(PART, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW | os.O_CLOEXEC,
                 0o600, dir_fd=root_fd)
    try:
        os.fchmod(fd, 0o600)
        with os.fdopen(fd, "wb", closefd=False) as file:
            file.write(data)
            file.flush()
        os.fsync(fd)
    finally:
        os.close(fd)
    st = _lstat(root_fd, MANIFEST)
    if st is not None and not _regular(st):
        raise UnsafeCache("unsafe previous manifest")
    os.replace(PART, MANIFEST, src_dir_fd=root_fd, dst_dir_fd=root_fd)


def _clear_owned(root_fd, check):
    """Remove only known app cache entries after validating the full tree."""
    st = _lstat(root_fd, MANIFEST)
    if st is not None and not _regular(st):
        raise UnsafeCache("unsafe manifest")
    st = _lstat(root_fd, PART)
    if st is not None and not _regular(st):
        raise UnsafeCache("unsafe manifest part")
    if _lstat(root_fd, COMPILED) is not None:
        if not shutil.rmtree.avoids_symlink_attacks:
            raise UnsafeCache("descriptor-safe recursive removal unavailable")
        _inventory(root_fd, check, hash_files=False, enforce_cap=False)
        # Invalidate before removal, so interruption never leaves a trusted
        # partial tree. The exclusive lease prevents other live ORT users.
        _safe_unlink(root_fd, MANIFEST)
        _safe_unlink(root_fd, PART)
        shutil.rmtree(COMPILED, dir_fd=root_fd)
    else:
        _safe_unlink(root_fd, MANIFEST)
        _safe_unlink(root_fd, PART)


class CacheLease:
    """One private cache entry. Hold until the matching ORT session is destroyed."""

    def __init__(self, root, root_fd, lock_fd, key, state):
        self.root = root
        self.root_fd = root_fd
        self.lock_fd = lock_fd
        self.key = key
        self.state = state
        self.path = root / COMPILED
        self.sealed = state == "hit"
        self.closed = False
        self.compiled_identity = _identity(_lstat(root_fd, COMPILED))[:2]

    @classmethod
    def acquire(cls, root: Path, key: dict, check=lambda: None):
        """Return a hit/miss lease, or None if unavailable/busy/unsafe.

        The cancellation callback is not swallowed. No provider is changed.
        The root is trusted app code or an explicitly supplied test directory;
        production must use default_root(), not an arbitrary environment path.
        """
        if fcntl is None or os.name != "posix":
            return None
        root_fd = lock_fd = None
        granted = False
        try:
            check()
            key = json.loads(_canonical(key))
            root, root_fd = _root_open(Path(root))
            lock_fd = _open_lock(root_fd)
            # The lock is held continuously until close(), including all
            # validation, cache creation and the caller's ORT session.
            with os.scandir(root_fd) as scan:
                if any(entry.name not in (LOCK, COMPILED, MANIFEST, PART) for entry in scan):
                    raise UnsafeCache("unexpected cache root entry")
            check()
            try:
                manifest = _read_manifest(root_fd)
            except InvalidManifest:
                manifest = None
            if isinstance(manifest, dict) and manifest.get("schema") == SCHEMA and manifest.get("key") == key:
                try:
                    actual = _inventory(root_fd, check)
                except CacheLimit:
                    actual = None
                if actual is not None and actual["files"] and manifest.get("inventory") == actual:
                    lease = cls(root, root_fd, lock_fd, key, "hit")
                    granted = True
                    return lease
            # Missing, stale or ordinary corrupt entries are rebuilt. A link
            # or foreign file causes _clear_owned to refuse; run without cache.
            _clear_owned(root_fd, check)
            check()
            _mkdir_private(COMPILED, root_fd)
            lease = cls(root, root_fd, lock_fd, key, "miss")
            granted = True
            return lease
        except (OSError, UnsafeCache, CacheLimit, InvalidManifest):
            return None
        finally:
            if not granted:
                if lock_fd is not None:
                    try:
                        fcntl.flock(lock_fd, fcntl.LOCK_UN)
                    finally:
                        os.close(lock_fd)
                if root_fd is not None:
                    os.close(root_fd)

    def _check_path(self):
        root_now = self.root.lstat()
        if (not _private_directory(root_now)
                or _identity(root_now)[:2] != _identity(os.fstat(self.root_fd))[:2]):
            raise UnsafeCache("cache root replaced")
        lock_now = _lstat(self.root_fd, LOCK)
        if lock_now is None or _identity(os.fstat(self.lock_fd)) != _identity(lock_now):
            raise UnsafeCache("cache lease lock replaced")
        current = _lstat(self.root_fd, COMPILED)
        if (current is None or not _private_directory(current)
                or _identity(current)[:2] != self.compiled_identity):
            raise UnsafeCache("compiled cache directory replaced")

    def seal(self, check=lambda: None) -> bool:
        """Call only after first successful inference and actual provider proof.

        A miss that cannot be sealed remains untrusted and is removed on close
        if structurally safe. Never delete compiled artifacts during a session.
        """
        if self.closed:
            return False
        try:
            check()
            self._check_path()
            if self.state == "hit":
                # The existing manifest was fully verified before ORT opened
                # it; never rewrite it to bless subsequent file changes.
                return True
            inventory = _inventory(self.root_fd, check)
            if not inventory["files"]:
                return False
            self._check_path()
            _write_manifest(self.root_fd, dict(schema=SCHEMA, key=self.key,
                                               inventory=inventory))
            self.sealed = True
            return True
        except (OSError, UnsafeCache, CacheLimit, InvalidManifest):
            return False

    def close(self):
        """Destroy ORT first, then release the cache lease."""
        if self.closed:
            return
        self.closed = True
        try:
            if self.state == "miss" and not self.sealed:
                self._check_path()
                _clear_owned(self.root_fd, lambda: None)
        except (OSError, UnsafeCache, CacheLimit, InvalidManifest):
            # A suspicious tree is never followed or force-deleted; no
            # manifest was published, and later acquisition fails closed.
            pass
        finally:
            try:
                fcntl.flock(self.lock_fd, fcntl.LOCK_UN)
            finally:
                os.close(self.lock_fd)
                os.close(self.root_fd)


def clear(root: Path) -> str:
    """Explicit app-controlled cache clearing: cleared / absent / busy / unavailable.

    Production UI must pass default_root(); tests may inject an isolated root.
    A live ORT session owns the nonblocking lock, so clearing never interrupts it.
    """
    if fcntl is None or os.name != "posix":
        return "unavailable"
    root = Path(root)
    if not root.exists() and not root.is_symlink():
        return "absent"
    root_fd = lock_fd = None
    try:
        _, root_fd = _root_open(root)
        try:
            lock_fd = _open_lock(root_fd)
        except BlockingIOError:
            return "busy"
        with os.scandir(root_fd) as scan:
            if any(entry.name not in (LOCK, COMPILED, MANIFEST, PART) for entry in scan):
                raise UnsafeCache("unexpected cache root entry")
        _clear_owned(root_fd, lambda: None)
        return "cleared"
    except (OSError, UnsafeCache, CacheLimit, InvalidManifest):
        return "unavailable"
    finally:
        if lock_fd is not None:
            try:
                fcntl.flock(lock_fd, fcntl.LOCK_UN)
            finally:
                os.close(lock_fd)
        if root_fd is not None:
            os.close(root_fd)
