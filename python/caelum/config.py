import json
import locale
import os
import re
import secrets
import stat
import tomllib
from dataclasses import asdict, dataclass, field, fields, replace
from pathlib import Path
from urllib.parse import urlparse

DEFAULT_HOTKEY = "CTRL + SUPER"
PORTAL_HOTKEY = "SUPER + ALT + V"


def resolve_backend(backend="auto"):
    if os.name == "nt":
        return "windows"
    if backend != "auto":
        return backend
    return "hyprland" if os.environ.get("HYPRLAND_INSTANCE_SIGNATURE") else "portable"


def default_hotkey(backend="auto"):
    return PORTAL_HOTKEY if resolve_backend(backend) == "portable" else DEFAULT_HOTKEY


@dataclass
class App:
    backend: str = "auto"
    hotkey: str = field(default_factory=default_hotkey)
    recording_mode: str = "hold"
    strategy: str = "single"
    max_recording_seconds: int = 180
    minimum_recording_ms: int = 200
    retry_expiry_seconds: int = 60
    high_contrast: bool = False
    microphone: str | int | None = None
    silence_dbfs: float = -60.0


@dataclass
class STT:
    engine: str = "online"
    local_model: str = ""
    local_threads: int = 0
    fallback: str = "none"
    local_device: str = "auto"
    local_idle_seconds: int = 300
    local_timeout_seconds: float = 300.0
    base_url: str = "https://api.groq.com/openai/v1"
    model: str = "whisper-large-v3-turbo"
    key_env: str = "GROQ_API_KEY"
    language: str = ""
    vocabulary: str = ""
    timeout_seconds: float = 15.0
    chunk_seconds: float = 7.0
    overlap_seconds: float = 0.8
    concurrency: int = 2


@dataclass
class Cleanup:
    replacements: dict = field(default_factory=dict)
    base_url: str = "https://api.groq.com/openai/v1"
    key_env: str = "GROQ_API_KEY"
    model: str = "openai/gpt-oss-20b"
    contributor_consent: str = ""
    reasoning_effort: str = ""
    timeout_seconds: float = 1.8
    online_replacements: bool = True


@dataclass
class Desktop:
    history_enabled: bool = True
    paste_formatted: bool = True
    check_updates: bool = True
    update_channel: str = "stable"
    theme: str = "dark"
    color_theme: str = "caelum"
    sidebar_visible: bool = True
    history_forever: bool = False
    retention_days: int = 30
    stt_usd_per_hour: float = 0.0


@dataclass
class Config:
    app: App = field(default_factory=App)
    stt: STT = field(default_factory=STT)
    cleanup: Cleanup = field(default_factory=Cleanup)
    desktop: Desktop = field(default_factory=Desktop)

    def same_runtime_settings(self, other):
        desktop = replace(
            self.desktop, theme=other.desktop.theme, color_theme=other.desktop.color_theme,
            sidebar_visible=other.desktop.sidebar_visible,
            update_channel=other.desktop.update_channel, check_updates=other.desktop.check_updates,
        )
        return replace(self, desktop=desktop) == other


def config_path():
    if os.name == "nt":
        return Path(os.environ["APPDATA"]) / "Caelum/config.toml"
    return Path(os.environ.get("XDG_CONFIG_HOME", Path.home() / ".config")) / "caelum/config.toml"


def data_dir():
    if os.name == "nt":
        return Path(os.environ["LOCALAPPDATA"]) / "Caelum"
    return Path(os.environ.get("XDG_DATA_HOME", Path.home() / ".local/share")) / "caelum"


class InvalidConfig(ValueError):
    """A malformed settings file, as distinct from an invalid settings patch."""

    def __init__(self, path, reason):
        super().__init__(reason)
        self.path = path


def _open_config_directory(path, *, create=False):
    """Open the owner-only config directory without following its final component."""
    directory = Path(path).parent
    if os.name == "nt":
        if create:
            directory.mkdir(parents=True, exist_ok=True)
        if directory.is_symlink():
            raise PermissionError("Caelum configuration directory must not be a symlink")
        return None
    if create:
        directory.mkdir(parents=True, exist_ok=True, mode=0o700)
    try:
        descriptor = os.open(
            directory, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW
        )
    except FileNotFoundError:
        if create:
            raise
        return None
    except OSError as error:
        raise PermissionError(
            "Caelum configuration directory must be owned by you with mode 700"
        ) from error
    try:
        details = os.fstat(descriptor)
        if not stat.S_ISDIR(details.st_mode) or details.st_uid != os.getuid():
            raise PermissionError(
                "Caelum configuration directory must be owned by you with mode 700"
            )
        if stat.S_IMODE(details.st_mode) != 0o700:
            # Older releases created this owner-controlled directory through the
            # ambient umask. Tighten it before inspecting any entries within it.
            os.fchmod(descriptor, 0o700)
            if stat.S_IMODE(os.fstat(descriptor).st_mode) != 0o700:
                raise PermissionError(
                    "Caelum configuration directory must be owned by you with mode 700"
                )
        return descriptor
    except Exception:
        os.close(descriptor)
        raise


def _open_private_file(directory, name, label, *, repair_read_only=False):
    try:
        descriptor = os.open(
            name, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK, dir_fd=directory
        )
    except FileNotFoundError:
        raise
    except OSError as error:
        raise PermissionError(f"{label} file must be owned by you with mode 600") from error
    try:
        details = os.fstat(descriptor)
        mode = stat.S_IMODE(details.st_mode)
        if not stat.S_ISREG(details.st_mode) or details.st_uid != os.getuid():
            raise PermissionError(f"{label} file must be owned by you with mode 600")
        if mode != 0o600:
            if not repair_read_only or mode & 0o022:
                raise PermissionError(f"{label} file must be owned by you with mode 600")
            # Config and onboarding files are not secrets. Owner-controlled legacy
            # files that were only over-readable can be tightened without trusting
            # content another UID could have changed.
            os.fchmod(descriptor, 0o600)
            if stat.S_IMODE(os.fstat(descriptor).st_mode) != 0o600:
                raise PermissionError(f"{label} file must be owned by you with mode 600")
        return descriptor
    except Exception:
        os.close(descriptor)
        raise


def _read_private_file(path, label, *, repair_read_only=False):
    path = Path(path)
    directory = _open_config_directory(path)
    if os.name == "nt":
        if path.is_symlink():
            raise PermissionError(f"{label} file must not be a symlink")
        return path.read_bytes()
    if directory is None:
        raise FileNotFoundError(path)
    try:
        descriptor = _open_private_file(
            directory, path.name, label, repair_read_only=repair_read_only
        )
        with os.fdopen(descriptor, "rb") as source:
            return source.read()
    finally:
        os.close(directory)


def _atomic_write_private(path, data, label, *, repair_read_only=False):
    path = Path(path)
    directory = _open_config_directory(path, create=True)
    prefix = {
        "Configuration": ".caelum-",
        "Credential": ".credentials-",
        "Onboarding": ".setup-",
    }[label]
    if os.name == "nt":
        import tempfile

        descriptor, temporary = tempfile.mkstemp(dir=path.parent, prefix=prefix)
        try:
            with os.fdopen(descriptor, "wb") as output:
                output.write(data)
                output.flush()
                os.fsync(output.fileno())
            os.replace(temporary, path)
        finally:
            Path(temporary).unlink(missing_ok=True)
        return
    temporary = None
    try:
        try:
            existing = _open_private_file(
                directory, path.name, label, repair_read_only=repair_read_only
            )
        except FileNotFoundError:
            pass
        else:
            os.close(existing)
        for _ in range(100):
            candidate = f"{prefix}{secrets.token_hex(8)}"
            try:
                descriptor = os.open(
                    candidate,
                    os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW,
                    0o600,
                    dir_fd=directory,
                )
            except FileExistsError:
                continue
            temporary = candidate
            break
        else:
            raise FileExistsError(f"Could not create a temporary {label.lower()} file")
        with os.fdopen(descriptor, "wb") as output:
            output.write(data)
            output.flush()
            os.fsync(output.fileno())
        os.replace(temporary, path.name, src_dir_fd=directory, dst_dir_fd=directory)
        temporary = None
    finally:
        if temporary is not None:
            try:
                os.unlink(temporary, dir_fd=directory)
            except FileNotFoundError:
                pass
        os.close(directory)


def initialize(path, data):
    """Create a new private config file without replacing an existing entry."""
    path = Path(path)
    directory = _open_config_directory(path, create=True)
    if os.name == "nt":
        flags = os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_BINARY
        descriptor = os.open(path, flags, 0o600)
    else:
        try:
            descriptor = os.open(
                path.name,
                os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW,
                0o600,
                dir_fd=directory,
            )
        except Exception:
            os.close(directory)
            raise
    try:
        with os.fdopen(descriptor, "wb") as output:
            output.write(data)
            output.flush()
            os.fsync(output.fileno())
    except BaseException:
        try:
            if directory is None:
                path.unlink()
            else:
                os.unlink(path.name, dir_fd=directory)
        except FileNotFoundError:
            pass
        raise
    finally:
        if directory is not None:
            os.close(directory)


def load(path=None):
    path = Path(path) if path else config_path()
    try:
        try:
            data = _read_private_file(path, "Configuration", repair_read_only=True)
        except FileNotFoundError:
            return Config()
        try:
            text = data.decode("utf-8-sig")
        except UnicodeDecodeError:
            if os.name != "nt":
                raise
            # Older Windows versions of Caelum wrote settings in the active code page.
            text = data.decode(locale.getencoding())
        return _parse(text)
    except ValueError as error:
        raise InvalidConfig(path, str(error)) from error


def _parse(text):
    data = tomllib.loads(text)
    if set(data) - {"app", "stt", "cleanup", "desktop"}:
        raise ValueError("Unknown configuration section")
    config = Config()
    for section, cls in (("app", App), ("stt", STT), ("cleanup", Cleanup), ("desktop", Desktop)):
        values = data.get(section, {})
        if not isinstance(values, dict):
            raise ValueError(f"[{section}] must be a table")
        if section == "app":
            values.pop("reduced_motion", None)  # Retired application preference.
            if "hotkey" not in values:
                values["hotkey"] = default_hotkey(values.get("backend", "auto"))
        if section == "desktop":
            values.pop("auto_copy", None)  # Clipboard delivery is automatic.
        if section == "stt":
            # Ignore retired preview settings when upgrading; never execute them.
            for retired in ("local_binary", "local_model_path"):
                values.pop(retired, None)
        if section == "cleanup":
            values.pop("style", None)
            # Existing profiles could omit the model to disable online refinement.
            values.setdefault("model", "")
            # Previously saved rules applied to local recognition only.
            values.setdefault("online_replacements", not bool(values.get("replacements")))
        if set(values) - {f.name for f in fields(cls)}:
            raise ValueError(f"Unknown option in {section}")
        defaults = cls()
        for key, value in values.items():
            expected = getattr(defaults, key)
            if expected is None:
                valid = isinstance(value, (str, int)) and not isinstance(value, bool)
            elif isinstance(expected, float):
                valid = type(value) in (int, float)
            else:
                valid = type(value) is type(expected)
            if not valid:
                raise ValueError(f"Invalid type for {section}.{key}")
        setattr(config, section, cls(**values))
    return validate(config)


def validate(config):
    a, s, c = config.app, config.stt, config.cleanup
    # The pre-catalog preview called Online "cloud". Preserve those configs.
    if s.engine == "cloud":
        s.engine = "online"
    if s.engine not in ("online", "local"):
        raise ValueError("Transcription engine must be online or local")
    if s.fallback not in ("none", "online", "local") or s.fallback == s.engine:
        raise ValueError("Fallback must be none or the other transcription engine")
    if type(s.local_threads) is not int or not 0 <= s.local_threads <= 256:
        raise ValueError("Local thread count must be between 0 and 256")
    if s.local_model:
        from .models import ModelError, get_model

        try:
            get_model(s.local_model)
        except ModelError:
            raise ValueError("Choose a known local speech model") from None
    if s.local_device not in ("auto", "gpu", "cpu"):
        raise ValueError("Local device must be auto, gpu, or cpu")
    if type(s.local_idle_seconds) is not int or not 0 <= s.local_idle_seconds <= 3600:
        raise ValueError("Idle unload must be between 0 and 3600 seconds")
    if not 10 <= s.local_timeout_seconds <= 1800:
        raise ValueError("Local timeout is invalid")
    if type(c.online_replacements) is not bool:
        raise ValueError("Online replacements must be true or false")
    if (not isinstance(c.replacements, dict) or len(c.replacements) > 200
            or any(not isinstance(key, str) or not key.strip() or len(key) > 200
                   or not isinstance(value, str) or len(value) > 1000
                   for key, value in c.replacements.items())):
        raise ValueError("Dictionary replacements must contain up to 200 text pairs")
    if len(s.vocabulary) > 4000:
        raise ValueError("Custom vocabulary must be at most 4000 characters")
    if a.backend not in ("auto", "hyprland", "portable"):
        raise ValueError("backend must be auto, hyprland, or portable")
    if config.desktop.update_channel not in ("stable", "nightly"):
        raise ValueError("Update channel must be stable or nightly")
    if config.desktop.theme not in ("system", "light", "dark"):
        raise ValueError("Theme must be system, light, or dark")
    if config.desktop.color_theme not in ("t3-code", "t3-chat", "grove", "ocean", "ember", "iris", "caelum", "caelum-iris", "caelum-ochre"):
        raise ValueError("Unknown color theme")
    if not 1 <= config.desktop.retention_days <= 3650:
        raise ValueError("Retention must be between 1 and 3650 days")
    if not 0 <= config.desktop.stt_usd_per_hour <= 1000:
        raise ValueError("STT hourly rate must be between 0 and 1000 USD")
    if a.recording_mode not in ("hold", "toggle"):
        raise ValueError("recording_mode must be hold or toggle")
    if a.strategy not in ("single", "chunked"):
        raise ValueError("strategy must be single or chunked")
    if not 1 <= a.max_recording_seconds <= 600 or not 100 <= a.minimum_recording_ms <= 2000:
        raise ValueError("Recording bounds are invalid")
    if not 1 <= a.retry_expiry_seconds <= 300 or not -90 <= a.silence_dbfs <= -30:
        raise ValueError("Retry/silence bounds are invalid")
    if not 2 <= s.chunk_seconds <= 15 or not 0.2 <= s.overlap_seconds < s.chunk_seconds / 2:
        raise ValueError("Chunk/overlap bounds are invalid")
    if not 1 <= s.concurrency <= 3 or not 1 <= s.timeout_seconds <= 60:
        raise ValueError("STT timeout/concurrency out of bounds")
    if not 0.2 <= c.timeout_seconds <= 10:
        raise ValueError("Cleanup timeout must be between 0.2 and 10 seconds")
    if c.reasoning_effort not in ("", "none", "minimal", "low", "medium", "high", "xhigh", "max"):
        raise ValueError("Invalid cleanup reasoning_effort")
    if not re.fullmatch(r"(?:[A-Z0-9_]+\s*\+\s*)*[A-Z0-9_]+", a.hotkey):
        raise ValueError("hotkey must use uppercase key names")
    pieces = [piece.strip() for piece in a.hotkey.split("+")]
    if len(pieces) < 2 or any(
        piece not in {"SUPER", "ALT", "CTRL", "SHIFT"} for piece in pieces[:-1]
    ):
        raise ValueError("Hotkey needs a SUPER, ALT, CTRL, or SHIFT modifier")
    modifier_only = pieces[-1] in {"SUPER", "ALT", "CTRL", "SHIFT"}
    modifiers = pieces if modifier_only else pieces[:-1]
    if len(set(modifiers)) != len(modifiers):
        raise ValueError("Hotkey modifiers must not repeat")
    for provider in (s, c):
        if s.engine == "local" and s.fallback != "online":
            continue  # Neither audio nor cleanup text can leave this machine.
        url = urlparse(provider.base_url)
        if url.scheme != "https" and not (
            url.scheme == "http" and url.hostname in ("localhost", "127.0.0.1")
        ):
            raise ValueError("Provider URL must use HTTPS (except localhost)")
        if url.username or url.password or url.query or url.fragment or not url.hostname:
            raise ValueError("Invalid provider URL")
    return config


def save(config, path=None):
    path = Path(path) if path else config_path()
    lines = []
    for section, values in asdict(config).items():
        lines.append(f"[{section}]")
        for key, value in values.items():
            if value is not None:
                encoded = ("{ " + ", ".join(json.dumps(k, ensure_ascii=False) + " = " +
                           json.dumps(v, ensure_ascii=False) for k, v in value.items()) + " }"
                           if isinstance(value, dict) else json.dumps(value, ensure_ascii=False))
                lines.append(f"{key} = {encoded}")
        lines.append("")
    text = "\n".join(lines)
    _parse(text)
    _atomic_write_private(
        path, text.encode("utf-8"), "Configuration", repair_read_only=True
    )


def backup_invalid_config(path):
    """Keep an owner-only, byte-for-byte backup; refuse a missing or repaired file."""
    path = Path(path)
    data = _read_private_file(path, "Configuration", repair_read_only=True)
    try:
        load(path)
    except InvalidConfig:
        pass
    else:
        raise ValueError("Settings are already valid. Retry the connection.")
    for _ in range(100):
        backup = path.with_name(f"{path.name}.{secrets.token_hex(8)}.bak")
        try:
            initialize(backup, data)
            break
        except FileExistsError:
            continue
    else:
        raise FileExistsError("Could not create a settings backup")
    try:
        if _read_private_file(path, "Configuration", repair_read_only=True) != data:
            raise ValueError("Settings changed during backup. Retry the connection.")
    except Exception:
        backup.unlink(missing_ok=True)
        raise
    return backup
