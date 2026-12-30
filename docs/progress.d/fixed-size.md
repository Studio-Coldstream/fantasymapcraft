# A brush whose recipe sets its size in map units says its size cannot change

#675. With a Land or Sea recipe whose body is sized in map units (none of the built-in packs has one; a pack from outside could), the size controls used to announce a new size while the brush stayed the same. Now `[`, `]`, the Smaller and Bigger buttons and a size typed in the brush picker refuse and say why ("… this brush's recipe sets its size in map units, so it cannot be made bigger or smaller."). The readout already shows the recipe's size. Crates: `ui-egui`.
