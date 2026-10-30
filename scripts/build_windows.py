"""Build a one-directory Windows candidate; no Python installation is required."""
from pathlib import Path
import subprocess,sys,shutil,json,hashlib,zipfile
from generate_assets import generate

root=Path(__file__).resolve().parents[1];version=(root/'VERSION').read_text().strip()
build=root/'build';out=root/'dist';out.mkdir(exist_ok=True);build.mkdir(exist_ok=True)
safe=build/'generated-release-assets';generate(safe)
assets=safe/'desktop/assets'
for pattern in ('*.json','*.js'):
    for path in (root/'desktop/assets').glob(pattern):shutil.copy2(path,assets/path.name)
subprocess.run([sys.executable,'-m','PyInstaller','--noconfirm','--clean','--onedir','--windowed',
    '--name','BDO-Vision','--icon',str(assets/'bdo-lite.ico'),'--paths',str(root/'desktop'),
    '--distpath',str(build/'frozen'),'--workpath',str(build/'pyinstaller'),'--specpath',str(build),
    '--add-data',str(assets)+';assets','--hidden-import','pywinauto','--hidden-import','comtypes',
    str(root/'desktop/app.py')],cwd=root,check=True)
stage=build/f'BDO-Vision-{version}-Windows';desktop=stage/'desktop';desktop.mkdir(parents=True,exist_ok=True)
shutil.copytree(build/'frozen/BDO-Vision',desktop,dirs_exist_ok=True)
shutil.copytree(assets,desktop/'assets',dirs_exist_ok=True)
for name in ('bdo-market-intelligence.html','VERSION','README.md','RELEASE_NOTES.md'):
    shutil.copy2(root/name,stage/name)
if (root/'docs/FRIEND-TEST.md').is_file():shutil.copy2(root/'docs/FRIEND-TEST.md',stage/'START-HERE.md')
(stage/'OPEN-BDO-VISION.bat').write_text('@echo off\nstart "" "%~dp0desktop\\BDO-Vision.exe"\n',encoding='ascii')
revision=subprocess.check_output(['git','rev-parse','HEAD'],cwd=root,text=True).strip()
files={str(path.relative_to(stage)).replace('\\','/'):hashlib.sha256(path.read_bytes()).hexdigest()
       for path in stage.rglob('*') if path.is_file() and path.name!='release-manifest.json'}
(stage/'release-manifest.json').write_text(json.dumps({'version':version,'git_commit':revision,
    'uncommitted_source':bool(subprocess.check_output(['git','status','--porcelain'],cwd=root,text=True).strip()),
    'entrypoint':'OPEN-BDO-VISION.bat','ocr_requirement':'Tesseract English required separately','files':files},indent=2))
archive=out/f'BDO-Vision-{version}-Windows.zip'
with zipfile.ZipFile(archive,'w',zipfile.ZIP_DEFLATED,compresslevel=6) as package:
    for path in stage.rglob('*'):
        if path.is_file():package.write(path,path.relative_to(stage.parent))
checksum=hashlib.sha256(archive.read_bytes()).hexdigest()
archive.with_suffix('.zip.sha256').write_text(checksum+'  '+archive.name+'\n',encoding='ascii')
print('Windows package:',archive);print('SHA256:',checksum)
