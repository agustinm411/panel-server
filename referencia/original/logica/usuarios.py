"""Usuarios y grupos del servidor remoto: lectura, altas, cambios y bajas.

Este módulo lee passwd y group, guarda los registros y ejecuta useradd,
usermod, userdel, groupadd, groupmod, groupdel y compañía. Los comandos de
alta y modificación los arma `logica.formularios_cuentas`.

Todo lo que modifica el servidor corre como root con la función `run_root`
que se le entrega. Si devuelve None (no se pudo elevar), las operaciones de
aquí también.
"""

import shlex

import command
from command import SSHSessionError
from logica import archivos


def parse_users(text):
    """Un registro por cuenta, con los campos de passwd."""
    users = []
    for line in text.splitlines():
        fields = line.split(":")
        if len(fields) < 7:
            continue
        name, _, uid, gid, gecos, home, shell = fields[:7]
        users.append({"name": name, "uid": uid, "gid": gid,
                      "comment": gecos, "home": home, "shell": shell})
    return users


def parse_groups(text):
    """Un registro por grupo, con los miembros ya separados."""
    groups = []
    for line in text.splitlines():
        fields = line.split(":")
        if len(fields) < 4:
            continue
        name, _, gid, members = fields[:4]
        groups.append({"name": name, "gid": gid,
                       "members": [m for m in members.split(",") if m]})
    return groups


class UserManager:
    """Estado de usuarios y grupos del servidor y operaciones sobre ellos."""

    def __init__(self, ssh_client, run_root):
        self.ssh_client = ssh_client
        self.run_root = run_root
        # Se guardan los registros completos: la lista muestra solo una
        # parte, pero el formulario de modificación necesita el resto.
        self.users = {}
        self.groups = []

    # --- Carga de datos ---------------------------------------------------

    def refresh(self):
        """Vuelve a leer usuarios y grupos. Lanza SSHSessionError."""
        users = parse_users(self.read_database("passwd"))
        groups = parse_groups(self.read_database("group"))
        self.users = {u["name"]: u for u in users}
        self.groups = groups

    def read_database(self, database):
        """Lee passwd o group vía getent, con /etc como respaldo."""
        result = command.execute_command(self.ssh_client,
                                         archivos.cmd_nombres(database))
        if not result.ok:
            raise SSHSessionError(result.stderr.strip() or
                                  f"No se pudo leer {database} (código {result.exit_status})")
        return result.stdout



    def user_names(self):
        return list(self.users)

    def group_names(self):
        return [g["name"] for g in self.groups]

    def group(self, groupname):
        return next(g for g in self.groups if g["name"] == groupname)

    def group_name(self, gid):
        """Nombre del grupo con ese GID; si no aparece, el GID tal cual."""
        for group in self.groups:
            if group["gid"] == gid:
                return group["name"]
        return gid

    def secondary_groups(self, username):
        """Grupos en los que el usuario figura como miembro."""
        return [g["name"] for g in self.groups if username in g["members"]]

    def primary_group_users(self, gid):
        """Usuarios que tienen ese grupo como primario."""
        return [u["name"] for u in self.users.values() if u["gid"] == gid]

    # --- Usuarios ---------------------------------------------------------

    def user_form_values(self, username):
        """Estado actual del usuario, para precargar el formulario."""
        record = self.users[username]
        return {
            "username": username,
            "newname": "",
            "uid": record["uid"],
            "group": self.group_name(record["gid"]),
            "groups": ",".join(self.secondary_groups(username)),
            "home": record["home"],
            "shell": record["shell"],
            "comment": record["comment"],
            "expire": "",
        }

    def create_user(self, cmd, username, password):
        """useradd y, si hay contraseña, chpasswd. None si se canceló."""
        result = self.run_root(cmd)
        if result is None:      # se canceló la elevación de privilegios
            return None
        if result.ok and password:
            result = self.set_password(username, password)
        return result

    def set_password(self, username, password):
        """Asigna la contraseña por stdin, nunca en la línea de comandos."""
        return self.run_root("chpasswd", stdin_text=f"{username}:{password}\n")

    def update_user(self, cmd, new_name, password):
        """usermod (si `cmd`) y la contraseña (si hay). None si se canceló o
        si no había nada que hacer."""
        result = None
        if cmd is not None:
            result = self.run_root(cmd)
            if result is None:  # se canceló la elevación de privilegios
                return None
        # La contraseña se aplica al nombre con el que quedó la cuenta
        if password and (result is None or result.ok):
            result = self.set_password(new_name, password)
        return result

    def delete_user_warning(self, username):
        """La pregunta de confirmación, con los avisos que correspondan."""
        record = self.users[username]
        message = f"¿Confirma la supresión del usuario '{username}'?"
        if record["uid"] == "0":
            message += "\n\nATENCIÓN: es una cuenta con UID 0 (root)."
        elif username == command.remote_username(self.ssh_client):
            message += "\n\nATENCIÓN: es la cuenta con la que está conectado."
        return message

    def home(self, username):
        return self.users[username]["home"]

    def delete_user(self, username, remove_home):
        cmd = "userdel -r " if remove_home else "userdel "
        cmd += shlex.quote(username)
        return self.run_root(cmd)

    # --- Grupos -----------------------------------------------------------

    def group_form_values(self, groupname):
        """Estado actual del grupo, para precargar el formulario."""
        record = self.group(groupname)
        return {
            "groupname": groupname,
            "newname": "",
            "gid": record["gid"],
            "members": ",".join(record["members"]),
        }

    def create_group(self, cmd, groupname, members):
        """groupadd y, si hay miembros, gpasswd. None si se canceló."""
        result = self.run_root(cmd)
        if result is None:      # se canceló la elevación de privilegios
            return None
        if result.ok and members:
            result = self.set_members(groupname, members)
        return result

    def set_members(self, groupname, members):
        """Fija la lista de miembros del grupo: reemplaza, no agrega."""
        return self.run_root(
            f"gpasswd -M {shlex.quote(','.join(members))} {shlex.quote(groupname)}")

    def update_group(self, cmd, new_name, members):
        """groupmod (si `cmd`) y los miembros (si cambiaron). None si se
        canceló o si no había nada que hacer."""
        result = None
        if cmd is not None:
            result = self.run_root(cmd)
            if result is None:  # se canceló la elevación de privilegios
                return None
        # Los miembros se aplican al nombre con el que quedó el grupo
        if members is not None and (result is None or result.ok):
            result = self.set_members(new_name, members)
        return result

    def delete_group_warning(self, groupname):
        """La pregunta de confirmación, con los avisos que correspondan."""
        record = self.group(groupname)
        message = f"¿Confirma la supresión del grupo '{groupname}'?"
        if record["members"]:
            message += ("\n\nEl grupo tiene estos miembros: "
                        + ", ".join(record["members"]))

        # groupdel se niega a borrar el grupo primario de una cuenta, así que
        # conviene avisarlo antes y no después con su mensaje de error.
        primary_of = self.primary_group_users(record["gid"])
        if primary_of:
            message += ("\n\nATENCIÓN: es el grupo primario de: "
                        + ", ".join(primary_of)
                        + ".\nNo se podrá eliminar mientras esas cuentas existan.")
        return message

    def delete_group(self, groupname):
        return self.run_root("groupdel " + shlex.quote(groupname))
