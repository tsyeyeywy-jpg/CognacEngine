"""Bounded offline import of a PresentMon console CSV. No binary or admin access required."""
import csv
import math
import os
from pathlib import Path
import statistics
import sys
import time

common = sys.modules["cognac_common"]


def summarize(path):
    if path.suffix.lower() != ".csv" or not path.is_file() or path.stat().st_size > 128 << 20:
        raise common.ApiError("Choose CSV PresentMon size 128 MiB.")
    streams = {}
    with path.open(encoding="utf-8-sig", newline="") as stream:
        reader = csv.DictReader(stream)
        columns = reader.fieldnames or []
        field = next((x for x in ("MsBetweenPresents", "CPUFrameTime", "FrameTime") if x in columns), None)
        if not field or "Application" not in columns:
            raise common.ApiError("In CSV No application names and frame intervals were found PresentMon.")
        for i, row in enumerate(reader):
            if i >= 1000000: raise common.ApiError("Divide the record into parts up to a million lines.")
            if Path(row.get("Application") or "").name.lower() != "cognac.exe": continue
            try:
                ms = float(row[field])
            except (TypeError, ValueError): continue
            if not (0 < ms <= 60000): continue
            key = (row.get("ProcessID"), row.get("SwapChainAddress"))
            if key not in streams and len(streams) >= 256: raise common.ApiError("Too many swap chains.")
            streams.setdefault(key, []).append(ms)
    if not streams:
        raise common.ApiError("There’s no frame intervals in the record Cognac.exe.")
    series = max(streams.values(),key=len)
    series.sort(reverse=True)
    n = len(series)
    def low(frac):
        return round(1000/statistics.fmean(series[:math.ceil(n*frac)]),2)
    limit = max(100.,statistics.median(series)*2)
    return dict(count=n, ms=round(statistics.fmean(series),2), fps=low(1), low1=low(.01) if n>=100 else None,
                low01=low(.001) if n>=1000 else None, hitches=sum(ms>limit for ms in series),
                threshold=round(limit,2), maximum=round(series[0],2), metric=field, streams=len(streams))


def history(ctx):
    items=ctx.read_json("presentmon",[])
    return {"items":[item for item in items[:40] if isinstance(item,dict)] if isinstance(items,list) else []}


def export_json(ctx, body):
    if ctx.isolated or not ctx.can_run: raise common.ApiError("Exports disabled in viewing mode.",status=409)
    items=history(ctx)["items"]
    if not items: raise common.ApiError("Import the record PresentMon.")
    path=ctx.pick_file("Preserve the results PresentMon",os.path.expanduser("~"),(("JSON","*.json"),),
                       save=True,name="cognac-presentmon-"+time.strftime("%Y%m%d-%H%M")+".json")
    if path:
        if Path(path).suffix.lower()!=".json": raise common.ApiError("Select a file JSON.")
        try: common.write_json_file(path, {"format":1,"items":items})
        except OSError as err: raise common.ApiError("It was not possible to maintain results: "+str(err)) from None
    return {"saved":path}


def import_csv(ctx, body):
    if ctx.isolated or not ctx.can_run: raise common.ApiError("Imports disabled in viewing mode.",status=409)
    label=common.arg_str(body,"label","",max_len=56).strip()
    filename=ctx.pick_file("Recording PresentMon","",(("CSV","*.csv"),))
    if not filename: return history(ctx)
    try:
        result=summarize(Path(filename))
    except (ValueError,OSError,csv.Error) as e:
        raise common.ApiError("I couldn’t read it CSV: "+str(e)) from None
    result.update(label=label or "No mark",time=time.time())
    ctx.update_json("presentmon",[],lambda items:[result,*(items[:39] if isinstance(items,list) else [])])
    return history(ctx)
