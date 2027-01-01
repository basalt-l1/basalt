#!/usr/bin/env bash
# Basalt 主网节点一键安装（Linux x86_64 预编译二进制，无需 Rust 编译）
# 用法:
#   curl -fsSL https://basaltpq.com/_dl/install.sh | bash -s -- [--dir /root/basalt] [--validator] [--no-run]
#   本地: bash install.sh [--dir /root/basalt] [--validator] [--no-run]
# 环境要求: Linux x86_64, glibc >= 2.35 (Ubuntu 22.04+/Debian 12+), ~2 GB 磁盘(同步后更大)
set -u

BASE_URL="https://basaltpq.com/_dl"
DIR="/root/basalt"
BOOTNODE="/dns4/p2p.basaltpq.com/tcp/443/wss/p2p/QmVPBmqVhe2FQUV8teq9ANYy6CVAaEa83zRPGaC6jfvcY3"
VALIDATOR=0
RUN=1

while [ $# -gt 0 ]; do
  case "$1" in
    --dir) DIR="$2"; shift 2 ;;
    --validator) VALIDATOR=1; shift ;;
    --no-run) RUN=0; shift ;;
    -h|--help) echo "用法: install.sh [--dir /root/basalt] [--validator] [--no-run]"; exit 0 ;;
    *) echo "未知参数: $1" >&2; exit 1 ;;
  esac
done

fail() { echo "[安装失败] $1" >&2; exit 1; }

# --- 环境检查 ---
ARCH=$(uname -m)
[ "$ARCH" = "x86_64" ] || fail "仅支持 Linux x86_64（当前 $ARCH）"
GLIBC_VER=$(ldd --version 2>/dev/null | head -n1 | awk '{print $NF}')
case "$GLIBC_VER" in *.* ) : ;; *) fail "检测不到 glibc 版本（需要 Ubuntu 22.04+/Debian 12+）" ;; esac
GLIBC_MAJOR=${GLIBC_VER%%.*}; GLIBC_MINOR=${GLIBC_VER#*.}
if [ "$GLIBC_MAJOR" -lt 2 ] || { [ "$GLIBC_MAJOR" -eq 2 ] && [ "$GLIBC_MINOR" -lt 35 ]; }; then
  fail "glibc $GLIBC_VER 过旧，需要 >= 2.35（Ubuntu 22.04+/Debian 12+）"
fi
command -v sha256sum >/dev/null || fail "缺少 sha256sum"
dl() { if command -v curl >/dev/null 2>&1; then curl -fL "$1" -o "$2"; else wget -qO "$2" "$1" || return 1; fi; }

mkdir -p "$DIR"

# --- 下载 ---
echo "[1/3] 下载节点二进制（约 52 MB）与链规格…"
dl "$BASE_URL/basalt-node" "$DIR/basalt-node" || fail "basalt-node 下载失败"
dl "$BASE_URL/spec-mainnet-raw.json" "$DIR/spec-mainnet-raw.json" || fail "链规格下载失败"
chmod +x "$DIR/basalt-node"

# --- 校验 ---
echo "[2/3] 校验 SHA-256…"
cat > "$DIR/SHA256SUMS" <<'EOF'
d2ec643085caf9ea3a7fd9822f81820397db1d9393306ec51dba26f5fabc0b0f  basalt-node
e62ffb81adc28e7dd964a6fc7283b2cf797bee0a321cccfd4338e0fa31193ef7  spec-mainnet-raw.json
EOF
( cd "$DIR" && sha256sum -c SHA256SUMS ) || fail "校验失败，下载文件不完整，请重试"

DATA="$DIR-data"
V_FLAG=""; [ "$VALIDATOR" = 1 ] && V_FLAG="--validator"
RUN_ARGS="--chain $DIR/spec-mainnet-raw.json --base-path $DATA $V_FLAG \
  --bootnodes $BOOTNODE --rpc-port 9944 --rpc-cors all --port 30333 \
  --no-telemetry --no-prometheus"

if [ "$RUN" = 0 ]; then
  echo "[3/3] 跳过启动（--no-run）"
  echo "手动启动: $DIR/basalt-node $RUN_ARGS"
  exit 0
fi

# --- 启动（systemd 可用则装服务，否则后台进程） ---
echo "[3/3] 启动节点…"
if command -v systemctl >/dev/null 2>&1 && [ "$(ps -p 1 -o comm= 2>/dev/null)" = "systemd" ]; then
  cat > /etc/systemd/system/basalt-node.service <<UNIT
[Unit]
Description=Basalt node
After=network-online.target
Wants=network-online.target

[Service]
ExecStart=$DIR/basalt-node $RUN_ARGS
Restart=always
RestartSec=10
User=root
LimitNOFILE=65535

[Install]
WantedBy=multi-user.target
UNIT
  systemctl daemon-reload
  systemctl enable --now basalt-node
  echo "服务已启动:"
  echo "  systemctl status basalt-node   # 状态"
  echo "  journalctl -u basalt-node -f   # 日志"
else
  mkdir -p "$DATA"
  nohup setsid "$DIR/basalt-node" $RUN_ARGS >> "$DIR/node.log" 2>&1 < /dev/null &
  echo "节点已在后台启动，日志: $DIR/node.log"
fi

sleep 6
echo "本机 RPC 自检:"
curl -s -m 8 -X POST -H 'Content-Type: application/json' \
  -d '{"id":1,"jsonrpc":"2.0","method":"system_health","params":[]}' http://127.0.0.1:9944 || true
echo
echo "完成。等 isSyncing=false 即同步完成。"
[ "$VALIDATOR" = 1 ] && echo "验证人模式：还需注册 Aura/GRANDPA 会话密钥并经公投加入验证人集合，见 https://basaltpq.com/network.html"
exit 0
