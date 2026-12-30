# realm.split: a cut from a lake back to the same lake splits the realm (#180)

`tools`' exact cut (`src/realm/cut.rs`) now traces each face with its holes. A cut from a lake back to the same lake
(its ends inside the realm and continued to the lake, or drawn on the lake's edge) used to be refused as passing too
close to a corner: the rest of the realm's outer edge carried no cut edge and was dropped, and only the cycle round its
hole (the lake with the cut) was kept, so both sides came out as the pocket. The cycle round a hole now joins the
face whose outer cycle is the smallest strictly round it, found exactly, so the pocket is cut off and the rest keeps the
realm. Cuts that join a hole to another ring, and the pinned corner cases, are refused as before.

Fixes #180. No roadmap checkbox changes. Crates: `tools`.
