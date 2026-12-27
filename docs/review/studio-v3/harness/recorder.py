#!/usr/bin/python3
"""Forward each JSON-RPC line byte for byte to the isolated, unmodified release helper.
Studio sends a notification with no response and waits synchronously for other messages.
"""
import json,os,pathlib,subprocess,sys,time
base=pathlib.Path(__file__).resolve().parent
log=base.parents[1]/"logs"/("mcp-%s.ndjson"%os.getpid())
with log.open("a",encoding="utf-8") as log_file:
    def log_msg(kind,s):
        log_file.write(json.dumps([time.time_ns(),kind,s.decode("utf-8","replace")],ensure_ascii=False)+"\n")
        log_file.flush()
    err=log.with_suffix(".stderr").open("wb")
    proc=subprocess.Popen([str(base/"solid-mcp-real"),*sys.argv[1:]],stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=err)
    try:
        for req in sys.stdin.buffer:
            log_msg("in",req)
            proc.stdin.write(req)
            proc.stdin.flush()
            if b'"id"' not in req:
                continue
            out=proc.stdout.readline()
            if not out: break
            log_msg("out",out)
            sys.stdout.buffer.write(out)
            sys.stdout.buffer.flush()
    finally:
        proc.stdin.close()
        status=proc.wait()
        err.write(("\nexit=%s\n"%status).encode())
        err.close()

