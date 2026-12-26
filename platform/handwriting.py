"""Read only local line crops. No network or downloaded Python code."""
import io
import json
import sys

import numpy as np
import onnxruntime as ort
from PIL import Image, ImageOps

boxes = json.loads(sys.argv[1])
image = Image.open(io.BytesIO(sys.stdin.buffer.read()))
if image.width * image.height > 80000000:
    raise ValueError("Scan too large")
image = image.convert("RGB")
options = ort.SessionOptions()
options.intra_op_num_threads = 3
def session(name):
    return ort.InferenceSession("onnx/" + name + "_model_quantized.onnx", options, providers=["CPUExecutionProvider"])
encoder, decoder = session("encoder"), session("decoder")
with open("tokenizer.json") as source:
    vocab = json.load(source)["model"]["vocab"]
def transcribe(crop):
    crop = crop.resize((384,384), Image.Resampling.BICUBIC)
    pixels = (np.asarray(crop, dtype=np.float32).transpose(2,0,1)[None] / 127.5) - 1
    state = encoder.run(None, {"pixel_values": pixels})[0]
    ids = [2]
    scores = []
    for _ in range(24):
        logits = decoder.run(["logits"], {"input_ids":np.array([ids],dtype=np.int64),
                                         "encoder_hidden_states":state})[0][0,-1]
        top_id = int(logits.argmax())
        if top_id == 2:
            break
        scores.append(float(1 / np.exp(logits - logits[top_id]).sum()))
        ids.append(top_id)
    text = "".join(vocab[i][0] for i in ids[1:] if i > 3).replace("▁", " ").strip()
    return (text, min(scores)) if text and top_id == 2 else ("", 0)


def schedule_grid(image):
    # P1 and P10 have paired dark rules around every fifth line.
    # Fit their pitch independently of handwriting and header recognition.
    w,h = image.size
    band = np.asarray(image.crop((int(.12*w),0,int(.46*w),h)).convert("L"))
    dark = (band < 165).mean(axis=1)
    peaks = np.flatnonzero(dark > .36)
    if not peaks.size:
        return []
    groups = np.split(peaks, np.where(np.diff(peaks)>h*.002)[0]+1)
    lines = np.array([g[dark[g].argmax()] for g in groups])/h
    best = None
    for count,start,pitch,x0,x1,x2 in [(30,.233,.0122,.21,.329,.378),(40,.26,.01315,.183,.3,.367)]:
        ticks = np.array([k for k in range(4,count+1) if k%5 in (4,0)])
        origins = lines[abs(lines-(start+4*pitch))<.033]-4*pitch
        for origin in np.append(origins,start):
            for step in np.linspace(pitch*.96,pitch*1.04,49):
                expected=origin+ticks*step
                nearest=lines[np.abs(expected[:,None]-lines).argmin(axis=1)]
                hits=abs(nearest-expected)<step*.18
                if hits.sum()<len(ticks)*.68:
                    continue
                slope,intercept=np.polyfit(ticks[hits],nearest[hits],1)
                score=hits.mean()-np.mean(abs(nearest[hits]-(intercept+ticks[hits]*slope)))/step
                if best is None or best[0]<score:
                    best=(score,count,intercept,slope,x0,x1,x2)
    if not best:
        return []
    _,n,top,step,x0,x1,x2=best
    return [[x0,top+i*step,x1,top+(i+1)*step,x2] for i in range(n)]


def normalized(text):
    return "".join(c for c in text.casefold() if c.isalpha())


grid = schedule_grid(image)
regions = grid or [box+[None] for box in boxes[:42]]
rows = []
for index, (left, top, right, bottom, end) in enumerate(regions):
    def cell(x0,x1,margin=0):
        return image.crop((round(x0*image.width),round((top+margin)*image.height),
                           round(x1*image.width),round((bottom-margin)*image.height)))
    margin = .00045 if grid else -.001
    crop = cell(left,right,margin)
    if np.mean(np.asarray(crop.convert("L"))<145)<.012:
        continue
    def prepare(tile):
        # Exclude printed rules and ditto marks before recognition.
        gray = np.asarray(tile.convert("L")).copy()
        mask = gray < 155
        gray[mask.mean(axis=1)>.57,:] = 255
        gray[:,mask.mean(axis=0)>.76] = 255
        active = np.flatnonzero((gray < 140).sum(axis=0)>1)
        if active.size:
            clusters = np.split(active,np.where(np.diff(active)>tile.width*.09)[0]+1)
            if len(clusters)>1 and clusters[0][-1]<tile.width*.26:
                active = np.concatenate(clusters[1:])
            gray = gray[:,active[0]:active[-1]+1]
        return ImageOps.expand(Image.fromarray(gray),border=(6,3),fill=255).convert("RGB")
    a,sa = transcribe(prepare(crop))
    enhanced = ImageOps.autocontrast(cell(left+.002,right-.002,margin+.00035).convert("L"),cutoff=1)
    b,sb = transcribe(prepare(enhanced))
    # Two independent renderings must agree. A third pass breaks a tie only
    # when it agrees with an existing reading, never by matching a target name.
    if not normalized(a) or normalized(a)!=normalized(b):
        c,sc = transcribe(crop)
        if normalized(c) and normalized(c)==normalized(a):
            b,sb=c,sc
        elif normalized(c) and normalized(c)==normalized(b):
            a,sa=c,sc
        else:
            continue
    if min(sa,sb)<.18 or max(sa,sb)<.4:
        continue
    role = ""
    if end:
        role_text,confidence = transcribe(prepare(cell(right,end,margin)))
        if confidence>=.35 and normalized(role_text) in ("head","wife","husband","son","daughter","mother","father","sister","brother"):
            role = normalized(role_text)
    rows.append([index+1,(a if sa>=sb else b).replace(" ,",","),round(min(sa,sb),3),role,[left,top,right,bottom]])
print(json.dumps({"lines":len(regions),"grid":len(grid),"rows":rows}))
