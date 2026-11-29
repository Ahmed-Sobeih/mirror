"""Local filesystem boundaries and verified backups for Mirror GUI."""
from contextlib import ExitStack, contextmanager
import fcntl
import hashlib
import json
import os
from pathlib import Path, PurePosixPath
import re
import shutil
import stat
import tempfile
import zipfile

MAX_ARCHIVE_BYTES = 512 * 1024 * 1024
MAX_ARCHIVE_FILES = 20_000
SAFE_NAME = re.compile(r"[A-Za-z0-9][A-Za-z0-9 ._-]{0,59}\Z")


class Problem(Exception):
    def __init__(self, message, code="invalid", status=400):
        super().__init__(message)
        self.code = code
        self.status = status


def name(value):
    if not isinstance(value, str) or not SAFE_NAME.fullmatch(value) or value.rstrip() != value:
        raise Problem("Use 1–60 letters, digits, spaces, dots, underscores or hyphens for the name.")
    return value


def under(raw, roots, *, directory=False, new=False):
    if not isinstance(raw, str) or len(raw) > 2_048 or not raw.strip() or any(ord(c) < 32 for c in raw):
        raise Problem("Enter a valid local path.")
    path = Path(raw).expanduser()
    if not path.is_absolute() or ".." in path.parts or not any(path.is_relative_to(root) for root in roots):
        raise Problem("Choose a path inside the configured Linux folders.")
    for piece in (*reversed(path.parents), path):
        if piece.is_symlink():
            raise Problem("Choose a direct path without symbolic links.")
    if new:
        if path.exists() or not path.parent.is_dir():
            raise Problem("Choose a new destination inside an existing folder.")
    elif directory and not path.is_dir():
        raise Problem("That folder could not be opened.")
    elif not directory and not path.is_file():
        raise Problem("That local file could not be opened.")
    return path


def private_dir(path):
    path.mkdir(mode=0o700, parents=True, exist_ok=True)
    metadata = path.lstat()
    if not stat.S_ISDIR(metadata.st_mode) or metadata.st_uid != os.getuid() or metadata.st_mode & 0o077:
        raise Problem("Choose an owner-only Linux folder for private Mirror files.")
    return path


def regular(path, limit):
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    with os.fdopen(fd, "rb") as stream:
        meta = os.fstat(stream.fileno())
        if not stat.S_ISREG(meta.st_mode) or meta.st_size > limit:
            raise Problem("That file exceeds the limit or is unsuitable.")
        data = stream.read(limit + 1)
        if len(data) != meta.st_size:
            raise Problem("That file changed while it was read.")
        return data


def write_new(path, data):
    if not isinstance(data, bytes):
        data = json.dumps(data, ensure_ascii=False, separators=(",", ":")).encode()
    fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o600)
    with os.fdopen(fd, "wb") as stream:
        stream.write(data)
        stream.flush()
        os.fsync(stream.fileno())
    return path


def sync_dir(path):
    fd = os.open(path, os.O_DIRECTORY | os.O_NOFOLLOW)
    try:
        os.fsync(fd)
    finally:
        os.close(fd)


def save_json(path, data):
    with tempfile.TemporaryDirectory(dir=path.parent) as temp:
        staged = write_new(Path(temp) / "state", data)
        os.replace(staged, path)
    sync_dir(path.parent)


def read_json(path, limit=4 * 1024 * 1024):
    return json.loads(regular(path, limit))


@contextmanager
def locked_nodes(nodes):
    with ExitStack() as stack:
        for node in sorted(set(nodes)):
            for child in ("control", "store"):
                path = node / child
                try:
                    fd = os.open(path, os.O_DIRECTORY | os.O_NOFOLLOW)
                    stack.callback(os.close, fd)
                    fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
                    meta = path.lstat()
                    opened = os.fstat(fd)
                    if (meta.st_dev, meta.st_ino) != (opened.st_dev, opened.st_ino):
                        raise Problem("A node folder changed during backup.", "node_changed", 409)
                except BlockingIOError:
                    raise Problem("Stop externally running nodes before backing up the network.", "node_busy", 409) from None
        yield


def file_digest(path):
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    with os.fdopen(fd, "rb") as stream:
        meta = os.fstat(stream.fileno())
        if not stat.S_ISREG(meta.st_mode) or meta.st_size > MAX_ARCHIVE_BYTES:
            raise Problem("The archive exceeds the size limit or is unsuitable.")
        digest = hashlib.sha256()
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(chunk)
        return digest.hexdigest()


def backup(root, archive, nodes):
    if archive.exists() or archive.with_suffix(".sha256").exists() or archive.is_relative_to(root):
        raise Problem("Choose a new archive name outside the network folder.")
    with locked_nodes(nodes), tempfile.TemporaryDirectory(dir=archive.parent) as tmp:
        staged = Path(tmp) / "archive.zip"
        size, files = 0, 0
        with zipfile.ZipFile(staged, "x", compression=zipfile.ZIP_DEFLATED, compresslevel=3) as bundle:
            for directory, dirs, names in os.walk(root):
                current = Path(directory)
                for basename in sorted(dirs + names):
                    path = current / basename
                    meta = path.lstat()
                    if not (stat.S_ISREG(meta.st_mode) or stat.S_ISDIR(meta.st_mode)):
                        raise Problem("The network contains a symbolic link or special file.")
                    if stat.S_ISREG(meta.st_mode) and meta.st_nlink != 1:
                        raise Problem("The network contains a multiply linked file.")
                    size += meta.st_size
                    files += 1
                    if size > MAX_ARCHIVE_BYTES or files > MAX_ARCHIVE_FILES:
                        raise Problem("The network exceeds the GUI archive limit.")
                    bundle.write(path, path.relative_to(root).as_posix())
                    after = path.lstat()
                    if (after.st_ino, after.st_size, after.st_mtime_ns) != (meta.st_ino, meta.st_size, meta.st_mtime_ns):
                        raise Problem("The network changed during backup. Stop other writers and retry.")
        check = file_digest(staged)
        verify_zip(staged)
        with staged.open("rb") as source, archive.open("xb") as destination:
            shutil.copyfileobj(source, destination)
            destination.flush()
            os.fsync(destination.fileno())
        if file_digest(archive) != check:
            raise Problem("Archive readback did not match its checksum.")
        write_new(archive.with_suffix(".sha256"), (check + "\n").encode())
        sync_dir(archive.parent)
        return check


def members(bundle):
    selected, total = set(), 0
    infos = bundle.infolist()
    if len(infos) > MAX_ARCHIVE_FILES:
        raise Problem("Too many archive entries.")
    for entry in infos:
        relative = PurePosixPath(entry.filename)
        kind = stat.S_IFMT(entry.external_attr >> 16)
        if (not relative.parts or relative.is_absolute() or ".." in relative.parts
                or "\\" in entry.filename or ":" in entry.filename
                or kind not in (0, stat.S_IFREG, stat.S_IFDIR) or relative in selected
                or entry.flag_bits & 1):
            raise Problem("The archive contains an unsupported path or file type.")
        total += entry.file_size
        if total > MAX_ARCHIVE_BYTES:
            raise Problem("The archive exceeds the restore limit.")
        selected.add(relative)
        yield entry, relative


def verify_zip(archive):
    with zipfile.ZipFile(archive) as bundle:
        list(members(bundle))
        if bundle.testzip() is not None:
            raise Problem("An archive entry did not pass its integrity check.")


def restore(archive, destination):
    expected = regular(archive.with_suffix(".sha256"), 256).decode().strip()
    if not re.fullmatch(r"[a-f0-9]{64}", expected) or file_digest(archive) != expected:
        raise Problem("The archive checksum does not match.", "checksum", 409)
    destination.mkdir(mode=0o700, exist_ok=False)
    try:
        with zipfile.ZipFile(archive) as bundle:
            for entry, relative in members(bundle):
                target = destination.joinpath(*relative.parts)
                if entry.is_dir():
                    target.mkdir(mode=0o700, parents=True, exist_ok=True)
                else:
                    target.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
                    with bundle.open(entry) as source, target.open("xb") as output:
                        shutil.copyfileobj(source, output)
                        output.flush()
                        os.fsync(output.fileno())
        if file_digest(archive) != expected:
            raise Problem("The archive changed during restore.")
        for root, _, _ in os.walk(destination, topdown=False):
            sync_dir(Path(root))
        sync_dir(destination.parent)
    except Exception:
        shutil.rmtree(destination)
        raise
    return expected
