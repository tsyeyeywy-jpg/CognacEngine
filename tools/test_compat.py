"""Run launcher tests against the reference runtime sources used in the launcher 1.5.0 tests.
The running City, the release files and the reference checkout are never written to."""
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
REFERENCE = '6b99941c398540599e3613d81b0247b4de997d03'


def main():
    fixtures = Path(sys.argv[1]).resolve(strict=True)
    head = subprocess.check_output(['git','-C',str(fixtures),'rev-parse','HEAD'],text=True).strip()
    if head != REFERENCE: raise SystemExit("Use the reference launcher v1.5.0 commit " + REFERENCE)
    with tempfile.TemporaryDirectory(prefix="ce-test-") as folder:
        dest = Path(folder)
        for name in ("runtime-src","runtime-next","mods"):
            shutil.copytree(fixtures/name,dest/name,ignore=shutil.ignore_patterns("target","__pycache__"))
        for name in ("launcher","docs","viewer","tests","tools"):
            shutil.copytree(ROOT/name,dest/name,ignore=shutil.ignore_patterns("__pycache__","build","*.pyc"))
        for name in ("README.md","AUTOUPDATE.md","RELEASE-GUIDE.md","LICENSE","CognacLauncher.bat"):
            shutil.copy2(ROOT/name,dest/name)
        return subprocess.call([sys.executable,"-B","-X","utf8","-m","unittest","discover",
                                "-s","tests","-p","test_cognac*.py"],cwd=dest)


if __name__=="__main__":
    sys.exit(main())
