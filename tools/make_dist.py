"""쓸 파일만 `dist/다품집` 에 모은다. 먼저 tools/build.py 를 한다."""
import subprocess, sys, pathlib, shutil
R = pathlib.Path(__file__).resolve().parent.parent
if subprocess.run([sys.executable, '-X', 'utf8', R / 'tools/licenses.py', 'check']).returncode: sys.exit(1)
D = R / 'dist/다품집'
(D / 'engine').mkdir(parents=True, exist_ok=True)
for a, b in [('target/release/dapumzip.exe', 'DapumZip.exe'), ('engine/7zz.exe', 'engine/7zz.exe'),
             ('engine/7-Zip-License.txt', 'engine/7-Zip-License.txt'), ('LICENSE', 'LICENSE.txt'), ('release/THIRD-PARTY.txt', 'THIRD-PARTY.txt'), ('README.md', '읽어 주세요.md')]:
    shutil.copyfile(R / a, D / b)
print(D, *sorted(p.relative_to(D).as_posix() for p in D.rglob('*') if p.is_file()), sep='\n  ')
