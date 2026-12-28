"""교차 검사 — 다품집이 만든 것을 다른 프로그램으로 풀고, 다른 프로그램이 만든 것을 다품집으로 푼다.

    python -X utf8 tests/cross_check.py <빈 작업 폴더>

반디집(bz.exe)·engine/7zz.exe·윈도 tar.exe·파이썬 zipfile 을 쓴다. 반디집이 없으면 그 항목은 건너뛴다.
"""
import hashlib, os, pathlib, random, shutil, struct, subprocess, sys, unicodedata, zipfile, zlib
from concurrent.futures import ThreadPoolExecutor

HERE = pathlib.Path(__file__).resolve().parent.parent
GZ = str(HERE / 'target/release/examples/gz.exe')
Z7 = str(HERE / 'engine/7zz.exe')
BZ = shutil.which('bz') or r'C:\Program Files\Bandizip\bz.exe'
TAR = r'C:\Windows\System32\tar.exe'
os.environ['DAPUMZIP_ENGINE'] = Z7
W = pathlib.Path(sys.argv[1]).resolve()
W.mkdir(parents=True, exist_ok=True)
if any(W.iterdir()):
    sys.exit('작업 폴더가 비어 있어야 합니다')
results = []


def run(*a, stdin=b''):
    r = subprocess.run([str(x) for x in a], input=stdin, capture_output=True, timeout=100)
    return r.returncode, (r.stdout + r.stderr).decode('utf-8', 'replace')


def tree(d):
    d = pathlib.Path('\\\\?\\' + str(pathlib.Path(d).resolve()))
    out = {}
    for p in d.rglob('*'):
        k = unicodedata.normalize('NFC', str(p.relative_to(d)))
        out[k] = 'DIR' if p.is_dir() else hashlib.sha256(p.read_bytes()).hexdigest()
    return out


def check(name, ok, note=''):
    results.append((name, bool(ok), note))


def make_source(d):
    rnd = random.Random(7)
    (d / '원고/빈 폴더').mkdir(parents=True)
    (d / '원고/125화 똠방각하.hwp').write_bytes(rnd.randbytes(70_000))
    (d / '원고/메모.txt').write_text('한글 내용입니다.\n' * 5000, encoding='utf-8')
    (d / 'empty.dat').write_bytes(b'')
    (d / '사진.jpg').write_bytes(rnd.randbytes(300_000))
    (d / '漢字 三國志.txt').write_text('曹操' * 1000, encoding='utf-8')
    (d / '이모지 😀.txt').write_text('x', encoding='utf-8')
    words = [rnd.randbytes(9).hex().encode() for _ in range(4000)]
    (d / '큰 글.txt').write_bytes(b' '.join(rnd.choice(words) for _ in range(1_500_000)))
    (d / '큰 난수.bin').write_bytes(rnd.randbytes(12_345_678))
    (d / '딱 1MB.bin').write_bytes(b'ab' * (1 << 19))
    (d / '1MB 넘음.bin').write_bytes(b'ab' * (1 << 19) + b'!')
    long = pathlib.Path('\\\\?\\' + str(d / '긴 경로' / ('가' * 80) / ('나' * 80) / ('다' * 80)))
    long.mkdir(parents=True)
    (long / '끝.txt').write_text('긴 경로', encoding='utf-8')
    for i in range(300):
        p = d / f'작은 것/{i % 7}/{i}.txt'
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_text(f'{i} ' * (i * 5), encoding='utf-8')


src = W / '원본 src'
src.mkdir()
make_source(src)
want = {'원본 src': 'DIR', **{'원본 src\\' + k: v for k, v in tree(src).items()}}
# 다른 프로그램은 긴 경로를 못 만드는 일이 있어 그 부분만 빼고도 비교한다.
short = {k: v for k, v in want.items() if '긴 경로' not in k}


def same(d, full=True):
    got = tree(d)
    if full:
        return got == want
    return {k: v for k, v in got.items() if '긴 경로' not in k} == short


def ours(kind, args, password=''):
    d = W / f'만들기 {kind}'
    d.mkdir()
    z = d / '묶음.zip'
    rc, out = run(GZ, 'c', z, *args, src)
    check(f'만들기 [{kind}]', rc == 0, out)
    pw = [f'-p{password}'] if password else []
    rc, out = run(GZ, 'x', z, d / 'g', *pw)
    check(f'  다품집으로 풀기 [{kind}]', rc == 0 and same(d / 'g'), out)
    rc, out = run(Z7, 't', z, stdin=(password + '\n').encode())
    check(f'  7-Zip 검사 [{kind}]', rc == 0 and 'Everything is Ok' in out, out[-400:])
    rc, out = run(Z7, 'x', '-y', '-snld', f'-o{d / "7"}', z, stdin=(password + '\n').encode())
    check(f'  7-Zip으로 풀기 [{kind}]', rc == 0 and same(d / '7', False), out[-400:])
    if os.path.exists(BZ):
        rc, out = run(BZ, 'x', '-y', f'-o:{d / "b"}', *([f'-p:{password}'] if password else []), z)
        check(f'  반디집으로 풀기 [{kind}]', rc == 0 and same(d / 'b', False), out[-300:])
    if '-s' not in ''.join(args):
        (d / 't').mkdir()
        rc, out = run(TAR, '-xf', z, '-C', d / 't', *(['--passphrase', password] if password else []))
        # 윈도 tar 는 누가 만든 zip 이든 이모지 이름을 읽지 못한다.
        got = {k: v for k, v in tree(d / 't').items() if '긴 경로' not in k}
        exp = {k: v for k, v in short.items() if '😀' not in k}
        check(f'  윈도 tar로 풀기 [{kind}]', got == exp, out[-300:])
    if not password and '-s' not in ''.join(args):
        with zipfile.ZipFile(z) as f:
            check(f'  파이썬 검사 [{kind}]', f.testzip() is None)
    if password:
        rc, out = run(GZ, 'x', z, d / 'w', '-p틀림')
        check(f'  틀린 암호 [{kind}]', rc != 0 and '암호가 맞지 않습니다' in out and not any((d / 'w').rglob('*')), out)
        rc, out = run(GZ, 'x', z, d / 'n')
        check(f'  암호 없이 [{kind}]', rc != 0 and '암호가 필요합니다' in out, out)
    if '-s' in ''.join(args):
        size = int([a for a in args if a.startswith('-s')][0][2:])
        parts = sorted(d.glob('묶음.z*'))
        check(f'  조각 크기 [{kind}]', len(parts) > 2 and all(p.stat().st_size <= size for p in parts), str([p.stat().st_size for p in parts]))
        (d / '묶음.z02').rename(d / '치움.bin')
        rc, out = run(GZ, 'l', z)
        check(f'  조각이 빠짐 [{kind}]', rc != 0 and '조각이 없습니다' in out and 'z02' in out, out)
        rc, out = run(GZ, 'l', d / '묶음.z01')
    return z


def raw_zip(path, entries, flag=0):
    """이름 바이트를 그대로 적는 작은 zip."""
    body, cd = b'', b''
    for name, data in entries:
        h = struct.pack('<5H3I2H', 20, flag, 0, 0, 0x5A21, zlib.crc32(data), len(data), len(data), len(name), 0)
        cd += b'PK\1\2' + struct.pack('<H', 20) + h + struct.pack('<3H2I', 0, 0, 0, 0, len(body)) + name
        body += b'PK\3\4' + h + name + data
    path.write_bytes(body + cd + b'PK\5\6' + struct.pack('<4H2IH', 0, 0, len(entries), len(entries), len(cd), len(body), 0))


def names():
    d = W / '이름'
    d.mkdir()
    raw_zip(d / 'old.zip', [('원고/똠방각하 펲시.hwp'.encode('cp949'), b'1'), (b'a.txt', b'2')])
    raw_zip(d / 'mac.zip', [(unicodedata.normalize('NFD', '한글 원고/각.txt').encode(), b'1')])
    raw_zip(d / 'jp.zip', [('三国志演義ぁぃぅ.txt'.encode('cp932'), b'1'), ('ガンダム.txt'.encode('cp932'), b'1')])
    raw_zip(d / 'evil.zip', [(b'../../evil.txt', b'1'), (b'ok/CON.txt', b'2'), (b'C:/x.txt', b'3'), (b'a.txt', b'4'), (b'A.TXT', b'5')])
    for n, exp in [('old', ['원고\\똠방각하 펲시.hwp', 'a.txt']), ('mac', ['한글 원고\\각.txt'])]:
        rc, out = run(GZ, 'x', d / f'{n}.zip', d / n)
        real = '\\\\?\\' + str(d / n)
        got = [os.path.relpath(os.path.join(a, f), real) for a, _, c in os.walk(real) for f in c]
        check(f'한글 이름 {n}', sorted(got) == sorted(exp), str(got))
    rc, out = run(GZ, 'l', d / 'jp.zip')
    check('일본어 이름(참고)', 'ガンダム' in out, out)
    rc, out = run(GZ, 'x', d / 'evil.zip', d / 'e/v/i/l')
    got = sorted(str(p.relative_to(d / 'e')) for p in (d / 'e').rglob('*') if p.is_file())
    check('바깥으로 나가는 이름을 막음', got == ['v\\i\\l\\A (2).TXT', 'v\\i\\l\\C_\\x.txt', 'v\\i\\l\\a.txt', 'v\\i\\l\\ok\\_CON.txt'], str(got))


def others():
    d = W / '다른 형식'
    d.mkdir()
    small = d / '자료'
    small.mkdir()
    (small / '한글.txt').write_text('내용' * 100, encoding='utf-8')
    (small / 'b.bin').write_bytes(random.Random(1).randbytes(50_000))
    exp = {'자료': 'DIR', **{'자료\\' + k: v for k, v in tree(small).items()}}
    run(Z7, 'a', '-t7z', d / 'a.7z', small)
    run(Z7, 'a', '-t7z', '-mhe=on', '-ptest1234', d / 'lock.7z', small)
    run(Z7, 'a', '-tzip', '-mm=LZMA', d / 'lzma.zip', small)
    run(Z7, 'a', '-tzip', '-mem=ZipCrypto', '-ptest1234', d / 'oldlock.zip', small)
    run(Z7, 'a', '-ttar', d / 'a.tar', small)
    run(Z7, 'a', '-tgzip', d / 'a.tar.gz', d / 'a.tar')
    run(Z7, 'a', '-txz', d / 'a.tar.xz', d / 'a.tar')
    run(Z7, 'a', '-tbzip2', d / 'a.tbz2', d / 'a.tar')
    run(Z7, 'a', '-t7z', '-v20k', d / 'v.7z', small)
    for n, pw in [('a.7z', ''), ('lock.7z', 'test1234'), ('lzma.zip', ''), ('oldlock.zip', 'test1234'), ('a.tar', ''),
                  ('a.tar.gz', ''), ('a.tar.xz', ''), ('a.tbz2', ''), ('v.7z.001', '')]:
        rc, out = run(GZ, 'x', d / n, d / ('풀기 ' + n), *([f'-p{pw}'] if pw else []))
        got = tree(d / ('풀기 ' + n)) if (d / ('풀기 ' + n)).exists() else {}
        check(f'풀기 {n}', rc == 0 and got == exp, out[-300:] + str(set(got) ^ set(exp)))
        if pw:
            rc, out = run(GZ, 'x', d / n, d / '틀림', '-pwrong')
            check(f'  틀린 암호 {n}', rc != 0 and '암호가 맞지 않습니다' in out, out)
            rc, out = run(GZ, 'x', d / n, d / '없음')
            check(f'  암호 없이 {n}', rc != 0 and '암호가 필요합니다' in out, out)
    (d / 'junk.7z').write_bytes(b'not an archive' * 50)
    rc, out = run(GZ, 'l', d / 'junk.7z')
    check('압축이 아닌 파일', rc != 0 and '오류' in out, out)
    if os.path.exists(BZ):
        for n, a in [('bz.zip', ['-fmt:zip']), ('bzlock.zip', ['-fmt:zip', '-p:test1234']), ('bzv.zip', ['-fmt:zip', '-v:100KB'])]:
            big = d / '반디 원본'
            if not big.exists():
                big.mkdir()
                (big / '한글 난수.bin').write_bytes(random.Random(3).randbytes(450_000))
            run(BZ, 'c', '-r', '-y', *a, d / n, big)
            rc, out = run(GZ, 'x', d / n, d / ('풀기 ' + n), '-ptest1234')
            got = tree(d / ('풀기 ' + n)) if (d / ('풀기 ' + n)).exists() else {}
            check(f'반디집이 만든 {n}', rc == 0 and tree(big).items() <= {k.split('\\', 1)[-1]: v for k, v in got.items()}.items(), out + str(got))


def damage():
    d = W / '망가짐'
    d.mkdir()
    (d / 's').mkdir()
    (d / 's/a.txt').write_text('가나다' * 9000, encoding='utf-8')
    (d / 's/b.bin').write_bytes(random.Random(5).randbytes(3000))
    run(GZ, 'c', d / 'g.zip', d / 's')
    good = (d / 'g.zip').read_bytes()
    rnd = random.Random(11)

    def one(i):
        b = bytearray(good)
        for _ in range(rnd.randint(1, 4)):
            b[rnd.randrange(len(b))] = rnd.randrange(256)
        if i % 5 == 0:
            b = b[:rnd.randrange(len(b))]
        p = d / f'x{i}.zip'
        p.write_bytes(b)
        rc, out = run(GZ, 'x', p, d / f'x{i}')
        return rc in (0, 1) and 'panicked' not in out, out
    with ThreadPoolExecutor(6) as ex:
        r = list(ex.map(one, range(120)))
    check('망가진 zip 120개에서 멈추지 않음', all(a for a, _ in r), str([o for a, o in r if not a][:2]))
    b = bytearray(good)
    i = good.index(b'b.bin') + 60
    b[i] ^= 1
    (d / 'crc.zip').write_bytes(b)
    rc, out = run(GZ, 'x', d / 'crc.zip', d / 'crc')
    check('내용이 바뀐 파일을 알아채고 남기지 않음', 'CRC' in out and not (d / 'crc/s/b.bin').exists() and (d / 'crc/s/a.txt').exists(), out)


def editing():
    d = W / '고치기'
    d.mkdir()
    a = d / '자료'
    a.mkdir()
    (a / '원고.hwp').write_bytes(b'old' * 9000)
    (a / '그대로.txt').write_text('그대로', encoding='utf-8')
    for kind, args in [('보통', []), ('암호', ['-ptest1234'])]:
        z = d / f'{kind}.zip'
        run(GZ, 'c', z, *args, a / '원고.hwp', a / '그대로.txt')
        n = d / f'새 {kind}'
        n.mkdir()
        (n / '원고.hwp').write_bytes(b'NEW' * 12000)
        (n / '더함.txt').write_text('더함', encoding='utf-8')
        rc, out = run(GZ, 'u', z, *args, n / '원고.hwp', n / '더함.txt')
        run(GZ, 'x', z, d / f'풀기 {kind}', *args)
        got = {p.name: p.read_bytes() for p in (d / f'풀기 {kind}').rglob('*')}
        exp = {'원고.hwp': b'NEW' * 12000, '더함.txt': '더함'.encode(), '그대로.txt': '그대로'.encode()}
        rc2, o2 = run(Z7, 't', z, stdin=b'test1234\n')
        check(f'압축 안 파일 바꾸기 [{kind}]', rc == 0 and got == exp and 'Everything is Ok' in o2, out + o2[-300:])
    # 반디집·7-Zip 이 만든 옛 암호 zip 도 고친 뒤 다른 파일이 살아 있어야 한다.
    z = d / '옛암호.zip'
    run(Z7, 'a', '-tzip', '-mem=ZipCrypto', '-ptest1234', z, a / '원고.hwp', a / '그대로.txt')
    rc, out = run(GZ, 'u', z, '-ptest1234', d / '새 보통/원고.hwp')
    rc2, o2 = run(Z7, 't', z, stdin=b'test1234\n')
    check('옛 암호 zip 고치기', rc == 0 and 'Everything is Ok' in o2, out + o2[-300:])
    before = z.read_bytes()
    rc, out = run(GZ, 'u', z, '-pbad', d / '새 보통/원고.hwp')
    check('틀린 암호로는 고치지 않음', rc != 0 and z.read_bytes() == before, out)
    left = [p.name for p in d.rglob('*dapumzip-tmp*')]
    check('임시 파일이 남지 않음', not left, str(left))


with ThreadPoolExecutor(5) as ex:
    jobs = [ex.submit(ours, '보통', []), ex.submit(ours, '암호', ['-ptest1234'], 'test1234'),
            ex.submit(ours, '분할', ['-s3000000']), ex.submit(ours, '분할+암호', ['-s4000001', '-ptest1234'], 'test1234'),
            ex.submit(names), ex.submit(others), ex.submit(damage), ex.submit(editing)]
    for j in jobs:
        j.result()
bad = [r for r in results if not r[1]]
for n, ok, note in results:
    print(('통과 ' if ok else '실패 ') + n + ('' if ok else '\n      ' + note.strip().replace('\n', '\n      ')[:700]))
print(f'\n{len(results)}개 가운데 {len(results) - len(bad)}개 통과')
sys.exit(bool(bad))
