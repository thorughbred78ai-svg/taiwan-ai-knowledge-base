#!/bin/sh
# timeout-guarded example
curl -s --max-time 50 -H "Content-Type: application/json" -d '{"q":"淹水預警要注意什麼？"}' http://127.0.0.1:8940/api/ask
