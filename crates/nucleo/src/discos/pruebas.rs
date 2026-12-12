//! Datos de ejemplo para las pruebas de discos: los del original.

pub const GB: u64 = 1024 * 1024 * 1024;

// Una VM de GCP: disco de arranque de 20 GB (ya agrandado en la consola, con
// la partición todavía en 10 GB) y un disco extra de 50 GB sin particiones.
pub const LSBLK: &str = concat!(
    r#"NAME="sda" KNAME="sda" PKNAME="" TYPE="disk" SIZE="21474836480" "#,
    r#"FSTYPE="" MOUNTPOINT="" LABEL="" UUID="" RO="0""#,
    "\n",
    r#"NAME="sda1" KNAME="sda1" PKNAME="sda" TYPE="part" SIZE="10630446592" "#,
    r#"FSTYPE="ext4" MOUNTPOINT="/" LABEL="cloudimg-rootfs" "#,
    r#"UUID="1111-aaaa" RO="0""#,
    "\n",
    r#"NAME="sda14" KNAME="sda14" PKNAME="sda" TYPE="part" SIZE="4194304" "#,
    r#"FSTYPE="" MOUNTPOINT="" LABEL="" UUID="" RO="0""#,
    "\n",
    r#"NAME="sda15" KNAME="sda15" PKNAME="sda" TYPE="part" SIZE="111149056" "#,
    r#"FSTYPE="vfat" MOUNTPOINT="/boot/efi" LABEL="UEFI" UUID="2222-bbbb" RO="0""#,
    "\n",
    r#"NAME="sdb" KNAME="sdb" PKNAME="" TYPE="disk" SIZE="53687091200" "#,
    r#"FSTYPE="ext4" MOUNTPOINT="" LABEL="datos" UUID="3333-cccc" RO="0""#,
    "\n",
    r#"NAME="sdc" KNAME="sdc" PKNAME="" TYPE="disk" SIZE="10737418240" "#,
    r#"FSTYPE="xfs" MOUNTPOINT="/srv/web" LABEL="" UUID="4444-dddd" RO="0""#,
    "\n",
);

// Inicio y tamaño en sectores: sda1 empieza en 227328 y mide ~10 GB.
pub const PARTICIONES: &str = "sda1 1 227328 20762591\nsda14 14 2048 8192\nsda15 15 10240 217088\n* \n";

pub const DF: &str = "Filesystem     1024-blocks    Used Available Capacity Mounted on\n\
/dev/sda1         10213572 3145728   7051460      31% /\n\
/dev/sda15          106858    6182    100677       6% /boot/efi\n\
/dev/sdc          10475520  104580  10370940       1% /srv/web\n";

pub const FSTAB: &str = "# /etc/fstab\n\
LABEL=cloudimg-rootfs / ext4 discard,errors=remount-ro 0 1\n\
LABEL=UEFI /boot/efi vfat umask=0077 0 1\n\
UUID=4444-dddd /srv/web xfs defaults,nofail 0 0\n";

pub const HERRAMIENTAS: &str = "growpart\nresize2fs\ne2fsck\nxfs_growfs\nfuser\nfindmnt\nwipefs\nmkfs.ext4\nmkfs.xfs\n";

pub fn salida_con(lsblk: &str, fstab: &str) -> String {
    format!(
        "==LSBLK==\n{lsblk}==PARTICIONES==\n{PARTICIONES}==DF==\n{DF}==FSTAB==\n{fstab}==HERRAMIENTAS==\n{HERRAMIENTAS}"
    )
}

pub fn salida() -> String {
    salida_con(LSBLK, FSTAB)
}
