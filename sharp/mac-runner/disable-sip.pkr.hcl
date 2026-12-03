# Cirrus Labs' template that turns System Integrity Protection off on a Tart machine, as their macOS 26 base image
# build runs it on its clone of the vanilla image: templates/disable-sip-with-username.pkr.hcl of
# https://github.com/cirruslabs/macos-image-templates, at 92a5e245cced. The machine boots into recovery, a Terminal runs
# `csrutil disable`, which asks for an administrator's name and password, and the machine halts.
#
# Two departures. The machine's CPUs, memory and disk are the ones sharp/bin/mac-runner gave it, as variables, where the
# template sets its own, so the plugin's `tart set` keeps them. And the recovery partition stays, where the plugin
# deletes it by default: sharp/bin/mac-runner adds the disk's Work container after it.
packer {
  required_plugins {
    tart = {
      version = ">= 1.12.0"
      source  = "github.com/cirruslabs/tart"
    }
  }
}

variable "vm_name" {
  type = string
}

variable "cpus" {
  type = number
}

variable "memory_gb" {
  type = number
}

variable "disk_gb" {
  type = number
}

source "tart-cli" "tart" {
  vm_name            = "${var.vm_name}"
  recovery           = true
  cpu_count          = var.cpus
  memory_gb          = var.memory_gb
  disk_size_gb       = var.disk_gb
  recovery_partition = "keep"
  communicator       = "none"
  boot_command = [
    # Skip over "Macintosh" and select "Options"
    # to boot into macOS Recovery
    "<wait60s><right><right><enter>",
    # Open Terminal
    "<wait10s><leftAltOn>T<leftAltOff>",
    # Disable SIP
    "<wait10s>csrutil disable<enter>",
    "<wait10s>y<enter>",
    "<wait10s>admin<enter>",
    "<wait10s>admin<enter>",
    # Shutdown
    "<wait10s>halt<enter>"
  ]
}

build {
  sources = ["source.tart-cli.tart"]
}
