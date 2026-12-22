"""Put small copies of the pictures in the log, for places that can't download artifacts."""
import base64, io, os, sys
from PIL import Image

for f in sorted(os.listdir(sys.argv[1])) if os.path.isdir(sys.argv[1]) else []:
    im = Image.open(os.path.join(sys.argv[1], f)).convert('RGB')
    im.thumbnail((1360, 1000))
    b = io.BytesIO()
    im.save(b, 'JPEG', quality=60)
    t = base64.b64encode(b.getvalue()).decode()
    print('SHOT', f, len(t))
    for i in range(0, len(t), 4000):
        print('B64', f, t[i:i + 4000])
