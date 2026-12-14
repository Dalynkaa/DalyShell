#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
VM_DIR="${HOME}/.cache/dalyshell-vm"
IMG_URL="https://geo.mirror.pkgbuild.com/images/latest/Arch-Linux-x86_64-cloudimg.qcow2"
BASE_IMG="${VM_DIR}/Arch-Linux-x86_64-cloudimg.qcow2"
DISK_IMG="${VM_DIR}/dalyshell-arch.qcow2"
SEED_ISO="${VM_DIR}/seed.iso"

if ! command -v qemu-system-x86_64 >/dev/null 2>&1; then
  echo "qemu-system-x86_64 not found. Install with: brew install qemu"
  exit 1
fi

mkdir -p "$VM_DIR"

if [[ ! -f "$BASE_IMG" ]] || ! qemu-img check -q "$BASE_IMG" >/dev/null 2>&1; then
  echo "Downloading official Arch Linux x86_64 cloud image (previous file missing or incomplete)..."
  rm -f "$BASE_IMG" "${BASE_IMG}.part" "$DISK_IMG"
  curl -fL --retry 3 -C - -o "${BASE_IMG}.part" "$IMG_URL"
  qemu-img check -q "${BASE_IMG}.part"
  mv "${BASE_IMG}.part" "$BASE_IMG"
fi

if [[ ! -f "$DISK_IMG" ]]; then
  qemu-img create -f qcow2 -F qcow2 -b "$BASE_IMG" "$DISK_IMG" 24G
fi

if [[ ! -f "$SEED_ISO" ]]; then
  SEED_DIR="$(mktemp -d)"
  cat > "${SEED_DIR}/meta-data" <<EOF
instance-id: dalyshell-arch
local-hostname: dalyshell-arch
EOF
  cat > "${SEED_DIR}/user-data" <<'EOF'
#cloud-config
users:
  - name: arch
    sudo: ALL=(ALL) NOPASSWD:ALL
    shell: /bin/bash
    lock_passwd: false
    plain_text_passwd: arch
chpasswd:
  list: |
    arch:arch
  expire: false
ssh_pwauth: true
runcmd:
  - mkdir -p /mnt/dalyshell
  - echo "dalyshell /mnt/dalyshell 9p trans=virtio,version=9p2000.L,rw,_netdev 0 0" >> /etc/fstab
  - mount -a || true
EOF
  hdiutil makehybrid -o "$SEED_ISO" "$SEED_DIR" -iso -joliet -default-volume-name cidata >/dev/null
  rm -rf "$SEED_DIR"
fi

echo "=== Booting Arch Linux x86_64 QEMU VM ==="
echo "Login: arch / arch (or SSH: ssh -p 2222 arch@localhost)"
echo "Workspace mounted inside VM at: /mnt/dalyshell"
echo ""

exec qemu-system-x86_64 \
  -M q35 \
  -m 6G \
  -smp 4 \
  -drive file="$DISK_IMG",if=virtio \
  -cdrom "$SEED_ISO" \
  -virtfs local,path="$ROOT",mount_tag=dalyshell,security_model=mapped-xattr,id=dalyshell \
  -netdev user,id=net0,hostfwd=tcp::2222-:22 \
  -device virtio-net-pci,netdev=net0 \
  -device virtio-vga \
  -display cocoa
