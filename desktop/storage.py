"""A persistent user profile shared by installs, with verified SQLite backups."""
import hashlib
import json
import os
import re
import shutil
import sqlite3
import tempfile
import time
import urllib.request
from contextlib import closing
from datetime import datetime
from pathlib import Path
from urllib.parse import urlsplit


def data_root():
    override=os.environ.get('BDO_VISION_DATA_DIR')
    if override:return Path(override).resolve()
    # Packaged Windows hosts can virtualize LocalAppData differently from a
    # desktop launch. A user-home profile has one physical path in both cases.
    return Path.home()/'.bdo-vision'


def atomic_write_text(path,text):
    """Replace a UTF-8 text file atomically, leaving the old file on failure."""
    path=Path(path);path.parent.mkdir(parents=True,exist_ok=True)
    handle,temporary=tempfile.mkstemp(prefix='.'+path.name+'.',suffix='.tmp',dir=str(path.parent))
    try:
        with os.fdopen(handle,'w',encoding='utf-8',newline='\n') as stream:
            stream.write(str(text));stream.flush();os.fsync(stream.fileno())
        os.replace(temporary,path)
    except BaseException:
        try:os.unlink(temporary)
        except OSError:pass
        raise
    return path


def profile_id(root):
    """Stable, non-reversible profile identity for local instance handshakes."""
    try:value=str(Path(root).resolve()).casefold()
    except OSError:value=str(root).casefold()
    return hashlib.sha256(value.encode('utf-8')).hexdigest()[:20]


def copy_database(source,target):
    target=Path(target);target.parent.mkdir(parents=True,exist_ok=True)
    with closing(sqlite3.connect(str(source),timeout=5)) as original,closing(sqlite3.connect(str(target),timeout=5)) as saved:
        original.execute('PRAGMA busy_timeout=5000');saved.execute('PRAGMA busy_timeout=5000')
        if original.execute('PRAGMA quick_check').fetchone()[0]!='ok':
            raise OSError('Source history is not readable; backup aborted')
        original.backup(saved)
        if saved.execute('PRAGMA integrity_check').fetchone()[0]!='ok':
            raise OSError('History backup could not be verified')


def atomic_copy_file(source,target):
    """Copy bytes through a temporary file and publish with one replace."""
    source=Path(source);target=Path(target);target.parent.mkdir(parents=True,exist_ok=True)
    handle,temporary=tempfile.mkstemp(prefix='.'+target.name+'.',suffix='.tmp',dir=str(target.parent));os.close(handle)
    try:
        with open(source,'rb') as original,open(temporary,'wb') as saved:
            shutil.copyfileobj(original,saved,1024*1024);saved.flush();os.fsync(saved.fileno())
        os.replace(temporary,target)
    except BaseException:
        try:os.unlink(temporary)
        except OSError:pass
        raise
    return target


def prepare_storage(legacy):
    root=data_root();root.mkdir(parents=True,exist_ok=True)
    legacy=Path(legacy)
    for stale in root.glob('.loot-migrate-*.sqlite3'):
        try:stale.unlink()
        except OSError:pass
    target=root/'loot-history.sqlite3'
    if target.exists() and not _database_is_readable(target,allow_empty=True):
        if target.is_symlink() or not target.is_file():
            raise OSError('Existing history path is not a readable SQLite file; it was not changed')
        recovery=root/('loot-history.corrupt-'+datetime.now().strftime('%Y%m%d-%H%M%S-%f')+'.sqlite3')
        os.replace(target,recovery)
        if not (legacy/'loot-history.sqlite3').exists():
            raise OSError('Existing history is unreadable; preserved as '+recovery.name)
    if not target.exists() and (legacy/'loot-history.sqlite3').exists():
        handle,temporary=tempfile.mkstemp(prefix='.loot-migrate-',suffix='.sqlite3',dir=str(root));os.close(handle)
        try:
            copy_database(legacy/'loot-history.sqlite3',temporary)
            os.replace(temporary,target)
        finally:
            try:os.unlink(temporary)
            except OSError:pass
    if not (root/'settings.json').exists() and (legacy/'settings.json').exists():
        try:atomic_copy_file(legacy/'settings.json',root/'settings.json')
        except OSError:pass
    cache=legacy/'market-item-database.json'
    if not (root/cache.name).exists() and cache.exists():
        try:atomic_copy_file(cache,root/cache.name)
        except OSError:pass
    return root


def _safe_backups(root,create=False):
    """Resolve the backup directory without following a link outside the profile."""
    root=Path(root);root.mkdir(parents=True,exist_ok=True);resolved_root=root.resolve()
    backups=root/'backups'
    if backups.exists() or backups.is_symlink():
        if backups.is_symlink():raise OSError('Backup folder is a link; refusing to use it')
        resolved=backups.resolve(strict=True)
        if resolved!=resolved_root/'backups' or not backups.is_dir():
            raise OSError('Backup folder is outside the profile; refusing to use it')
    elif create:
        backups.mkdir(parents=False,exist_ok=False)
    return backups


def prune_backups(root,keep_auto=8):
    """Keep recent automatic startup backups; never remove manual backups."""
    try:backups=_safe_backups(root)
    except OSError:return []
    if not backups.is_dir():return []
    candidates=[]
    for folder in backups.iterdir():
        if folder.is_symlink() or not folder.is_dir():continue
        if not re.fullmatch(r'\d{8}-\d{6}-\d{6}-startup',folder.name):continue
        candidates.append(folder)
    candidates.sort(key=lambda folder:folder.name,reverse=True)
    removed=[]
    base=backups.resolve()
    for folder in candidates[max(0,int(keep_auto)):]:
        try:
            if folder.is_symlink() or folder.resolve().parent!=base:continue
            shutil.rmtree(folder);removed.append(folder)
        except OSError:
            continue
    return removed


def cleanup_stale_backups(root):
    """Remove interrupted staging folders; final backups are left untouched."""
    try:backups=_safe_backups(root)
    except OSError:return []
    if not backups.is_dir():return []
    base=backups.resolve();removed=[]
    for folder in backups.iterdir():
        if not folder.name.startswith('.') or not folder.name.endswith('.building'):continue
        if folder.is_symlink() or not folder.is_dir():continue
        try:
            if folder.resolve().parent!=base:continue
            shutil.rmtree(folder);removed.append(folder)
        except OSError:continue
    return removed


def _file_digest(path):
    digest=hashlib.sha256()
    with open(path,'rb') as stream:
        for chunk in iter(lambda:stream.read(1024*1024),b''):digest.update(chunk)
    return digest.hexdigest()


def _source_signature(root):
    """Fingerprint the copied files; small sidecars use content, not mtime."""
    signature={}
    for name in ('loot-history.sqlite3','settings.json','gear-builds.json','gear-builds.previous.json','inventory-snapshot.json'):
        path=Path(root)/name
        try:
            if name=='loot-history.sqlite3':
                status=path.stat()
                counter=None
                try:
                    with open(path,'rb') as handle:header=handle.read(100)
                    if len(header)>=100 and header[:16]==b'SQLite format 3\x00':counter=int.from_bytes(header[24:28],'big')
                except OSError:pass
                signature[name]=[status.st_size,status.st_mtime_ns,counter]
            else:
                signature[name]=[_file_digest(path)]
        except OSError:pass
    return signature


def _backup_sidecars_match(folder,signature):
    for name,expected in signature.items():
        if name=='loot-history.sqlite3':continue
        path=folder/name
        try:
            if not path.is_file() or [_file_digest(path)]!=expected:return False
        except OSError:return False
    return True


def _validated_backup_folder(backups,name):
    if not isinstance(name,str) or not name or Path(name).name!=name:return None
    folder=backups/name
    try:
        if folder.is_symlink() or not folder.is_dir() or folder.resolve().parent!=backups.resolve():return None
        return folder
    except OSError:return None


def _database_is_readable(database,allow_empty=False):
    database=Path(database)
    try:
        if database.is_symlink() or not database.is_file():return False
        # SQLite treats a zero-byte file as a new empty database, but a copied
        # backup must contain an actual database.
        if database.stat().st_size==0:return allow_empty
        with closing(sqlite3.connect(database.resolve().as_uri()+'?mode=ro',uri=True,timeout=5)) as check:
            check.execute('PRAGMA busy_timeout=5000')
            return check.execute('PRAGMA quick_check').fetchone()[0]=='ok'
    except (sqlite3.Error,OSError):return False


def _backup_database_is_readable(folder):
    return _database_is_readable(folder/'loot-history.sqlite3',allow_empty=False)


def backup_profile(root,label='manual',skip_if_unchanged=False):
    root=Path(root);label=''.join(ch for ch in str(label) if ch.isalnum() or ch in '-_')[:24] or 'manual'
    backups=_safe_backups(root,create=True)
    cleanup_stale_backups(root)
    signature=_source_signature(root)
    marker=backups/'.startup-source.json'
    if skip_if_unchanged and label=='startup':
        try:
            previous=json.loads(marker.read_text(encoding='utf-8'))
            if not isinstance(previous,dict):raise ValueError('Invalid startup marker')
            folder=_validated_backup_folder(backups,previous.get('folder'))
            if previous.get('signature')==signature and folder and \
                    ('loot-history.sqlite3' not in signature or _backup_database_is_readable(folder)) and \
                    _backup_sidecars_match(folder,signature):
                return folder
        except (OSError,ValueError,KeyError,TypeError,AttributeError):pass
    folder=backups/(datetime.now().strftime('%Y%m%d-%H%M%S-%f')+'-'+label)
    temporary=backups/('.'+folder.name+'.building')
    temporary.mkdir(parents=True,exist_ok=False)
    try:
        if (root/'loot-history.sqlite3').exists():copy_database(root/'loot-history.sqlite3',temporary/'loot-history.sqlite3')
        if (root/'settings.json').exists():shutil.copyfile(root/'settings.json',temporary/'settings.json')
        for name in ('gear-builds.json','gear-builds.previous.json','inventory-snapshot.json'):
            if (root/name).exists():shutil.copyfile(root/name,temporary/name)
        atomic_write_text(temporary/'README.txt','Verified BDO Vision history and settings backup. Original data is retained.\n')
        os.replace(temporary,folder)
    finally:
        if temporary.exists():shutil.rmtree(temporary,ignore_errors=True)
    if label=='startup':
        try:atomic_write_text(marker,json.dumps({'folder':folder.name,'signature':signature,'at':time.time()}))
        except OSError:pass
    prune_backups(root)
    return folder


class InstanceLock:
    """The OS releases this lock even after a crash; no stale PID deletes data."""
    def __init__(self,root):self.path=Path(root)/'instance.lock';self.file=None

    def acquire(self):
        import msvcrt
        self.path.parent.mkdir(parents=True,exist_ok=True)
        handle=open(self.path,'a+b')
        if handle.tell()==0:handle.write(b'0');handle.flush()
        handle.seek(0)
        try:msvcrt.locking(handle.fileno(),msvcrt.LK_NBLCK,1)
        except OSError:handle.close();return False
        self.file=handle;return True

    def release(self):
        if self.file:
            import msvcrt
            self.file.seek(0);msvcrt.locking(self.file.fileno(),msvcrt.LK_UNLCK,1);self.file.close();self.file=None


def local_bridge_origin(value):
    """Return a safe loopback origin, or None for userinfo/paths/foreign hosts."""
    try:
        parsed=urlsplit(str(value))
        if parsed.scheme!='http' or parsed.hostname not in ('127.0.0.1','localhost'):return None
        if parsed.username or parsed.password or parsed.query or parsed.fragment:return None
        if parsed.path not in ('','/'):return None
        if parsed.port is None:return None
        return f'http://{parsed.hostname}:{parsed.port}'
    except (TypeError,ValueError):return None


def focus_existing(root):
    """Use the authenticated local instance ID, never guess a listening port."""
    try:
        status=json.loads((Path(root)/'runtime-status.json').read_text(encoding='utf-8'))
        if not isinstance(status,dict):return False
        base=local_bridge_origin(status.get('base_url'))
        if not base:return False
        with urllib.request.urlopen(base+'/health',timeout=2) as response:health=json.load(response)
        if not isinstance(health,dict) or health.get('app_id')!='bdo-vision':return False
        expected=status.get('profile_id')
        actual=health.get('profile_id')
        if expected:
            if actual!=expected:return False
        elif not health.get('data_path') or Path(health['data_path']).resolve()!=Path(root).resolve():
            return False
        body=json.dumps({'instance_id':health['instance_id']}).encode()
        request=urllib.request.Request(base+'/show',data=body,headers={'Content-Type':'application/json'})
        with urllib.request.urlopen(request,timeout=2) as response:return response.status==200
    except (OSError,ValueError,KeyError,TypeError,AttributeError):return False
