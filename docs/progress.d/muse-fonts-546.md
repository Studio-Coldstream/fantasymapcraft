# A build with the wrong label fonts fails (#546)

- platform: the build script checks the faces of both font manifests together: a face listed twice across them, or another face in Source Serif 4's place, is refused naming the file and the face, where four faces of any kind passed before.
