# The app's two coin pictures from one square render: python3 scripts/coin.py <render.png>
import sys
from PIL import Image
im = Image.open(sys.argv[1]).convert("RGB"); w = im.width
im.resize((1200, 1200), Image.LANCZOS).save("ui/public/coin.webp", quality=86, method=6)
im.crop((int(w*.27), int(w*.07), int(w*.73), int(w*.53))).resize((128, 128), Image.LANCZOS).save("ui/public/coin-small.webp", quality=90)
