ObjC.import("AppKit");
ObjC.import("PDFKit");

// osascript runs this fixed source inside Seatbelt. It only draws the page and never creates
// a PDFView, handles annotations or opens a document-supplied destination.
// oxlint-disable-next-line no-unused-vars -- osascript calls run.
function run(args) {
  const data = $.NSFileHandle.fileHandleWithStandardInput.readDataToEndOfFile;
  const pdf = $.PDFDocument.alloc.initWithData(data);
  const number = Number(args[0]);
  if (pdf.isNil() || pdf.isLocked || number < 1 || number > pdf.pageCount)
    return "";
  const page = pdf.pageAtIndex(number - 1);
  const image = page.thumbnailOfSizeForBox($.NSMakeSize(1000, 1000), 1); // PDF crop box
  const bitmap = $.NSBitmapImageRep.imageRepWithData(image.TIFFRepresentation);
  const png = bitmap.representationUsingTypeProperties(4, $({})); // PNG
  return `${pdf.pageCount}\n${ObjC.unwrap(png.base64EncodedStringWithOptions(0))}`;
}
