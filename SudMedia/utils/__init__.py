"""Boîte à outils de SudMedia, organisée en sous-packages thématiques.

Chaque sous-package s'importe directement (``SudMedia.utils.<sous-package>``) :
- filesystem : chemins d'archives, scans récursifs et quarantaine
- hashing : empreintes binaires (SHA256), perceptuelles (dHash) et index de similarité (BK-tree)
- image : configuration Pillow, formats, métadonnées, SVG et redimensionnement
- cutout : détourage des images par un modèle local
- progress : barre de progression universelle
- metrics : analyse de qualité, de taille et bilans d'opération
- folder_archive : compression, décompression et vérification d'archives ZIP / TAR.XZ
- duplicate : détection de doublons exacts et similaires
- ocr : extraction de texte, intégration Tesseract OCR et PDF
- office : conversion et optimisation de documents bureautiques (Excel/PDF, DOCX)
- video : conversion de vidéos et de sons par FFmpeg

Le code générique (fichiers, console, formats) vit dans ``SudCore``.
"""
