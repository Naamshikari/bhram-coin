# source this: starts the test network of apps/web/devnet, nine days ago, and
# sets BHRAM_DEVNET_URL and BHRAM_GENESIS. It ends with the shell.
BHRAM_DEVNET_DAYS_AGO=9 "$1" > devnet.out & devnet_pid=$!
trap 'kill $devnet_pid' EXIT
for _ in $(seq 100); do [ -s devnet.out ] && break; sleep 0.1; done
read -r BHRAM_GENESIS devnet_port < devnet.out
export BHRAM_GENESIS BHRAM_DEVNET_URL="http://127.0.0.1:$devnet_port"
echo "test network at $BHRAM_DEVNET_URL"
