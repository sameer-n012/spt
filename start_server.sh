#!/bin/bash

server_bin="./target/release/spt-server" # from cargo build --release --bin spt-server

nohup $server_bin &
