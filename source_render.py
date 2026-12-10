"""Draw decoded Unity sprite layers onto a Qt painter."""

from PySide6.QtCore import QRectF, Qt
from PySide6.QtGui import QImage, QPainter, QPainterPath, QTransform

from source_preview import slice_rects


def paint_source_layer(painter, layer, viewport, origin, scale, cached_masks, picture):
    mode = (QPainter.CompositionMode.CompositionMode_Plus if layer.additive
            else QPainter.CompositionMode.CompositionMode_SourceOver)
    painter.save()
    if layer.clip_bottom is not None:
        bottom = origin.y()-layer.clip_bottom*scale
        painter.setClipRect(QRectF(viewport.left(),viewport.top(),viewport.width(),bottom-viewport.top()),
                            Qt.ClipOperation.IntersectClip)
    painter.setCompositionMode(mode)
    if not layer.masks:
        paint_source_sprite(painter,layer,origin,scale,picture)
    else:
        width,height = round(viewport.width()),round(viewport.height())
        center = origin-viewport.topLeft()
        key = tuple((id(mask.image),mask.matrix) for mask in layer.masks)
        mask = cached_masks.get(key)
        if mask is None:
            mask = QImage(width,height,QImage.Format.Format_ARGB32_Premultiplied)
            mask.fill(Qt.GlobalColor.transparent)
            compose = QPainter(mask)
            for part in layer.masks:
                paint_source_sprite(compose,part,center,scale,picture)
            compose.end()
            cached_masks[key] = mask
        image = QImage(width,height,QImage.Format.Format_ARGB32_Premultiplied)
        image.fill(Qt.GlobalColor.transparent)
        compose = QPainter(image)
        compose.setRenderHint(QPainter.RenderHint.SmoothPixmapTransform)
        paint_source_sprite(compose,layer,center,scale,picture)
        compose.resetTransform()
        compose.setOpacity(1)
        compose.setCompositionMode(QPainter.CompositionMode.CompositionMode_DestinationIn if layer.mask_mode == 1
                                   else QPainter.CompositionMode.CompositionMode_DestinationOut)
        compose.drawImage(0,0,mask)
        compose.end()
        painter.drawImage(viewport.topLeft(),image)
    painter.restore()


def paint_source_sprite(painter, layer, center, scale, picture):
    a,b,c,d,x,y = layer.matrix
    painter.setTransform(QTransform(a*scale,-c*scale,-b*scale,d*scale,
                                    center.x()+x*scale,center.y()-y*scale))
    painter.setOpacity(layer.alpha)
    rect = QRectF(layer.x,-layer.top,layer.width,layer.height)
    if layer.cross_amount is not None:
        # The original shader keeps a texel when either tapered axis
        # reaches it. Clip the sprite to the union of those two diamonds.
        amount = max(0,min(1,layer.cross_amount))
        if not amount:
            return
        pivot = rect.center()
        cross = QPainterPath()
        cross.setFillRule(Qt.FillRule.WindingFill)
        for half_width,half_height in ((rect.width()/2,rect.height()*amount/2),
                                       (rect.width()*amount/2,rect.height()/2)):
            cross.moveTo(pivot.x()-half_width,pivot.y())
            cross.lineTo(pivot.x(),pivot.y()-half_height)
            cross.lineTo(pivot.x()+half_width,pivot.y())
            cross.lineTo(pivot.x(),pivot.y()+half_height)
            cross.closeSubpath()
        painter.setClipPath(cross,Qt.ClipOperation.IntersectClip)
    if layer.source_rect is not None:
        painter.drawImage(rect,picture(layer.image,layer.tint),QRectF(*layer.source_rect))
    elif layer.slices is None:
        painter.drawImage(rect,picture(layer.image,layer.tint))
    else:
        source_image = picture(layer.image,layer.tint)
        for source,(u,v,w,h) in slice_rects(layer.image,layer.width,layer.height,*layer.slices):
            painter.drawImage(QRectF(layer.x+u,v-layer.top,w,h),source_image,QRectF(*source))
