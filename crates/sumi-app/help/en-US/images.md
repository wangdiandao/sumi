# Use Images in Sumi

## Insert

- Write `![description](path/to/image.png)`, or drag or paste an image into the document.
- Paths can be relative to the document (`images/cat.png`), absolute, or web addresses.

## Where inserted images go

Preferences under Image decide what happens when an image is inserted: keep the original path, or copy it into a folder such as `./assets`. A document can choose its own folder with `typora-copy-images-to` in its front matter.

## Tips

- Keep images next to your documents and use relative paths, so the folder can be moved or put under version control as a whole.
- Remote images are loaded directly from the web when the document opens.
