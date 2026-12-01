# rust

for every validation, check, or assertion in code, explain why it's needed in
comments, the validation must meet any of these criteria to exist: validate
otherwise fail silently and cause damage; from untrusted inputs and enters
control plane; or the data protocol damands it.

always relatively import, never use crate::.

start log message and comments with lowercase.

aviod _ in module names, prefer rtconf over runtime_config.
