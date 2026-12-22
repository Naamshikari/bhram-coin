# The app's coin from a square render: python3 scripts/coin.py <render.png>
import sys
from PIL import Image
im = Image.open(sys.argv[1]).convert("RGB")
im.resize((1200, 1200), Image.LANCZOS).save("ui/public/coin.webp", quality=86, method=6)
