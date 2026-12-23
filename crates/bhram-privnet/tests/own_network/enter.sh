#!/bin/sh
# Runs a command in a network of its own whose only interface is loopback:
# nothing outside can be reached. Loopback gets the extra addresses
# 10.10.0.1 to 10.29.0.1.
UP="import socket as s,fcntl,struct
k=s.socket(s.AF_INET,s.SOCK_DGRAM)
fcntl.ioctl(k,0x8914,struct.pack('16sh',b'lo',0x49))
for i in range(10,30):
 fcntl.ioctl(k,0x8916,struct.pack('16sHH4s8x',b'lo:%d'%i,2,0,bytes([10,i,0,1])))"
export UP BHRAM_OWN_NETWORK=1
exec unshare --map-root-user --net sh -c 'python3 -c "$UP" && exec "$0" "$@"' "$@"
