# Turns job files (first line a commit, then cargo lines) into a build matrix.
import glob, json, os, re
out = []
for f in sorted(glob.glob('ci/jobs/*.txt')):
    l = [x.strip() for x in open(f) if x.strip()]
    assert re.fullmatch('[0-9a-f]{40}', l[0]), f
    for c in l[1:]:
        assert re.fullmatch(r'cargo (test|build|check|run|clippy) [A-Za-z0-9 _=.,:/+-]*', c), c
    out.append({'name': os.path.basename(f)[:-4], 'commit': l[0], 'lines': '\n'.join(l[1:])})
print('m=' + json.dumps({'include': out}))
