#include "floor_scheme_view.h"

#include <QGraphicsTextItem>
#include <QFont>
#include <QPainterPath>
#include <QWheelEvent>
#include <algorithm>
#include <cmath>

namespace {
QString asText(const rust::String &s) {
  return QString::fromUtf8(s.data(), static_cast<qsizetype>(s.size()));
}
void label(QGraphicsScene &scene, qreal x, qreal y, const QString &value,
           const QColor &color) {
  auto *item = scene.addText(value);
  item->setFont(QFont("Arial", 15));
  item->setDefaultTextColor(color);
  item->setPos(x, y);
}
void arrow(QGraphicsScene &scene, QPointF from, QPointF to, const QColor &color,
           qreal width = 2.2) {
  QPen pen(color, width);
  scene.addLine(QLineF(from, to), pen);
  const QPointF delta = to - from;
  const qreal size = std::hypot(delta.x(), delta.y());
  if (size < 1) return;
  const QPointF unit = delta / size;
  const QPointF side(-unit.y(), unit.x());
  scene.addLine(QLineF(to, to-unit*9+side*4), pen);
  scene.addLine(QLineF(to, to-unit*9-side*4), pen);
}
void support(QGraphicsScene &scene, QPointF point, int kind, qreal normal,
             const QColor &color, bool conditional) {
  QPen pen(color, 2);
  if (conditional) pen.setStyle(Qt::DashLine);
  if (kind == 1) {
    scene.addLine(QLineF(point.x()-9, point.y()-22, point.x()-9, point.y()+22), pen);
    for (int i = -2; i <= 2; ++i)
      scene.addLine(QLineF(point.x()-9, point.y()+i*9,
                           point.x()-18, point.y()+i*9+7), pen);
    return;
  }
  const bool horizontal = kind == 3 && std::abs(std::cos(normal)) > 0.9;
  if (horizontal) {
    const qreal sign = std::cos(normal) > 0 ? -1 : 1;
    QPainterPath triangle;
    triangle.moveTo(point);
    triangle.lineTo(point + QPointF(sign*18, -12));
    triangle.lineTo(point + QPointF(sign*18, 12));
    triangle.closeSubpath();
    scene.addPath(triangle, pen);
    const qreal wall = point.x()+sign*(kind == 3 ? 26 : 20);
    if (kind == 3) scene.addEllipse(point.x()+sign*22-3, point.y()-3, 6, 6, pen);
    scene.addLine(QLineF(wall, point.y()-18, wall, point.y()+18), pen);
    return;
  }
  QPainterPath triangle;
  triangle.moveTo(point);
  triangle.lineTo(point + QPointF(-17, 18));
  triangle.lineTo(point + QPointF(17, 18));
  triangle.closeSubpath();
  scene.addPath(triangle, pen);
  if (kind == 3) {
    scene.addEllipse(point.x()-11, point.y()+18, 6, 6, pen);
    scene.addEllipse(point.x()+5, point.y()+18, 6, 6, pen);
  }
  const qreal ground = point.y() + (kind == 3 ? 29 : 21);
  scene.addLine(QLineF(point.x()-22, ground, point.x()+22, ground), pen);
  for (int i = -2; i <= 2; ++i)
    scene.addLine(QLineF(point.x()+i*9, ground, point.x()+i*9-6, ground+7), pen);
}
} // namespace

FloorSchemeView::FloorSchemeView(QWidget *parent) : QGraphicsView(parent) {
  setScene(&scene_);
  setRenderHints(QPainter::Antialiasing | QPainter::TextAntialiasing);
  setDragMode(QGraphicsView::ScrollHandDrag);
  setTransformationAnchor(QGraphicsView::AnchorUnderMouse);
}

void FloorSchemeView::wheelEvent(QWheelEvent *event) {
  const qreal factor = event->angleDelta().y() > 0 ? 1.15 : 1.0/1.15;
  const qreal newScale = transform().m11()*factor;
  if (newScale >= 0.08 && newScale <= 20) scale(factor, factor);
  event->accept();
}

void FloorSchemeView::setScheme(const QVector<mohr::NodeDto> &nodes,
                                const QVector<mohr::RodDto> &rods,
                                const QVector<mohr::PointLoadDto> &pointLoads,
                                const QVector<mohr::FloorSegmentDto> &segments,
                                const QVector<mohr::FloorHingeDto> &hinges,
                                const QVector<mohr::ReactionDto> &reactions,
                                bool fromRight, bool pinOnRight, bool reactionActual, int decimals,
                                const QColor &background, const QColor &foreground,
                                const QColor &supports, const QColor &loads,
                                const QColor &reactionsColor) {
  const bool preserveView = hasScheme_ && !segments.isEmpty();
  const QPointF previousCenter = mapToScene(viewport()->rect().center());
  scene_.clear();
  setBackgroundBrush(background);
  if (segments.isEmpty() || nodes.isEmpty()) {
    hasScheme_ = false;
    label(scene_, 20, 20, tr("Нажмите «Построить и рассчитать»."), foreground);
    scene_.setSceneRect(scene_.itemsBoundingRect().adjusted(-30, -30, 30, 30));
    return;
  }
  qreal minX = nodes.front().x, maxX = nodes.front().x;
  for (const auto &node : nodes) {
    minX = std::min(minX, node.x);
    maxX = std::max(maxX, node.x);
  }
  const qreal scaleX = std::clamp(900.0 / std::max(1.0, maxX-minX), 35.0, 130.0);
  const qreal pi = std::acos(-1.0);
  const auto screenX = [minX, scaleX](qreal x) { return 100 + (x-minX)*scaleX; };
  QVector<int> order;
  for (int i = 0; i < segments.size(); ++i) order.append(i);
  std::sort(order.begin(), order.end(), [&](int a, int b) {
    // Подвешенные участки идут выше несущих. Начало построения выбирает
    // порядок нумерации участков одного уровня, а не направление передачи сил.
    if (segments[a].stage != segments[b].stage)
      return segments[a].stage < segments[b].stage;
    const qreal leftA = nodes[segments[a].first_node].x;
    const qreal leftB = nodes[segments[b].first_node].x;
    return fromRight ? leftA > leftB : leftA < leftB;
  });
  int maxStage = 0;
  for (const auto &part : segments)
    maxStage = std::max(maxStage, static_cast<int>(part.stage));
  label(scene_, 18, 3,
        reactionActual
          ? tr("Пунктир — условные связи; сплошные — реальные опоры. Реакции: по фактическому направлению.")
          : tr("Пунктир — условные связи; сплошные — реальные опоры. Реакции: +X вправо, +Y вверх."),
        foreground);
  int previousStage = -1;
  for (int displayed = 0; displayed < order.size(); ++displayed) {
    const int index = order[displayed];
    const auto &part = segments[index];
    const auto &left = nodes[part.first_node], &right = nodes[part.last_node];
    const qreal y = 170 + part.stage*270;
    const qreal x0 = screenX(left.x), x1 = screenX(right.x);
    const bool suspended = part.bending_rank == 0;
    if (part.stage != previousStage) {
      label(scene_, 20, y-145, tr("Этаж %1").arg(maxStage+1-part.stage), foreground);
      previousStage = part.stage;
    }
    label(scene_, x0, y-112,
          tr("Участок %1: %2—%3")
            .arg(displayed+1).arg(asText(left.id), asText(right.id)), foreground);
    scene_.addLine(QLineF(x0, y, x1, y), QPen(foreground, 3));
    struct DistributedSpan { qreal from, to, value; };
    QVector<DistributedSpan> distributed;
    for (const auto &rod : rods) {
      if (rod.start >= static_cast<uint>(nodes.size()) ||
          rod.end >= static_cast<uint>(nodes.size())) continue;
      const qreal a = nodes[rod.start].x, b = nodes[rod.end].x;
      if (std::min(a, b) < left.x-1e-8 || std::max(a, b) > right.x+1e-8) continue;
      if (std::abs(rod.qy) > 1e-10)
        distributed.append({screenX(std::min(a,b)), screenX(std::max(a,b)), rod.qy});
    }
    std::sort(distributed.begin(), distributed.end(),
              [](const auto &a, const auto &b) { return a.from < b.from; });
    QVector<DistributedSpan> merged;
    for (const auto &span : distributed) {
      if (!merged.isEmpty() && std::abs(merged.last().to-span.from) < 1e-7 &&
          std::abs(merged.last().value-span.value) < 1e-10)
        merged.last().to = span.to;
      else
        merged.append(span);
    }
    for (const auto &span : merged) {
      const qreal bar = y-38;
      scene_.addLine(QLineF(span.from,bar,span.to,bar), QPen(loads,2));
      const int count = std::max(2, static_cast<int>((span.to-span.from)/48));
      for (int step = 0; step <= count; ++step) {
        const qreal x = span.from+(span.to-span.from)*step/count;
        if (span.value < 0) arrow(scene_, {x,bar}, {x,y-6}, loads,1.5);
        else arrow(scene_, {x,y-6}, {x,bar}, loads,1.5);
      }
      label(scene_, (span.from+span.to)/2-25, y-73,
            tr("q=%1").arg(span.value,0,'f',decimals), loads);
    }
    for (const auto &rod : rods) {
      if (rod.start >= static_cast<uint>(nodes.size()) ||
          rod.end >= static_cast<uint>(nodes.size())) continue;
      const qreal a = nodes[rod.start].x, b = nodes[rod.end].x;
      if (std::min(a, b) < left.x-1e-8 || std::max(a, b) > right.x+1e-8) continue;
      for (const auto &load : pointLoads) {
        if (load.rod != rod.index) continue;
        const qreal x = screenX(a+(b-a)*load.xi);
        if (std::abs(load.fy) > 1e-10) {
          if (load.fy < 0) arrow(scene_,{x,y-58},{x,y-7},loads);
          else arrow(scene_,{x,y+58},{x,y+7},loads);
          label(scene_,x+8,y-69,
                tr("F=%1").arg(load.fy,0,'f',decimals),loads);
        }
        if (std::abs(load.mz) > 1e-10) {
          QPainterPath arc;
          arc.arcMoveTo(x-23,y-23,46,46,load.mz > 0 ? -40 : 220);
          arc.arcTo(x-23,y-23,46,46,load.mz > 0 ? -40 : 220,
                    load.mz > 0 ? 260 : -260);
          scene_.addPath(arc,QPen(loads,2));
          label(scene_,x+22,y-45,
                tr("M=%1").arg(load.mz,0,'f',decimals),loads);
        }
      }
    }
    for (const auto &node : nodes) {
      if (node.x < left.x-1e-8 || node.x > right.x+1e-8) continue;
      const qreal x = screenX(node.x);
      const bool boundaryHinge = std::any_of(hinges.begin(), hinges.end(),
        [&](const auto &hinge) { return hinge.node_index == node.index; });
      if (boundaryHinge) {
        scene_.addEllipse(x-6,y-6,12,12,QPen(foreground,2),QBrush(background));
      } else {
        scene_.addEllipse(x-3,y-3,6,6,QPen(foreground),QBrush(foreground));
      }
      label(scene_, x+7,y-23,asText(node.id),foreground);
      if (node.support != 0 && !boundaryHinge)
        support(scene_, {x,y+5}, node.support, node.normal_deg*pi/180.0,
                supports, false);
      if (!boundaryHinge && std::abs(node.fy) > 1e-10) {
        if (node.fy < 0) arrow(scene_,{x,y-55},{x,y-8},loads);
        else arrow(scene_,{x,y+55},{x,y+8},loads);
        label(scene_,x+8,y-62,tr("F=%1").arg(node.fy,0,'f',decimals),loads);
      }
      if (!boundaryHinge && std::abs(node.mz) > 1e-10) {
        QPainterPath arc;
        arc.arcMoveTo(x-23,y-23,46,46,node.mz > 0 ? -40 : 220);
        arc.arcTo(x-23,y-23,46,46,node.mz > 0 ? -40 : 220,
                  node.mz > 0 ? 260 : -260);
        scene_.addPath(arc,QPen(loads,2));
        label(scene_,x+22,y-45,tr("M=%1").arg(node.mz,0,'f',decimals),loads);
      }
      if (node.index < static_cast<uint>(reactions.size())) {
        const auto &reaction = reactions[node.index];
        if (std::abs(reaction.y) > 1e-9) {
          const bool upward = !reactionActual || reaction.y > 0;
          if (upward) arrow(scene_,{x+25,y+84},{x+25,y+39},reactionsColor);
          else arrow(scene_,{x+25,y+39},{x+25,y+84},reactionsColor);
          label(scene_,x+32,y+51,
                tr("Rᵧ=%1").arg(reactionActual ? std::abs(reaction.y) : reaction.y,
                                  0,'f',decimals),reactionsColor);
        }
      }
    }
    if (suspended) {
      support(scene_,{x0,y+7},pinOnRight ? 3 : 2,pi/2,supports,true);
      support(scene_,{x1,y+7},pinOnRight ? 2 : 3,pi/2,supports,true);
    } else if (part.ground_rank == 2 && part.bending_rank == 2) {
      // Две вертикальные опоры не удерживают горизонтальное движение.
      // Пунктирная горизонтальная связь показывает передачу через шарнир.
      const bool rightHinge = std::any_of(hinges.begin(), hinges.end(),
        [&](const auto &h) { return h.node_index == part.last_node; });
      support(scene_,{rightHinge ? x1 : x0,y},3,0,supports,true);
    }
    for (const auto &hinge : hinges) {
      if (hinge.node_index != part.first_node && hinge.node_index != part.last_node) continue;
      const bool onLeftPart = hinge.node_index == part.last_node;
      const qreal force = onLeftPart ? hinge.fy : -hinge.fy;
      const qreal x = screenX(nodes[hinge.node_index].x);
      if (std::abs(force) > 1e-9) {
        const bool upward = !reactionActual || force > 0;
        if (upward) arrow(scene_,{x-27,y+82},{x-27,y+38},reactionsColor);
        else arrow(scene_,{x-27,y+38},{x-27,y+82},reactionsColor);
        label(scene_,x-100,y+88,
              tr("V%1=%2").arg(asText(nodes[hinge.node_index].id))
                .arg(reactionActual ? std::abs(force) : force,0,'f',decimals),reactionsColor);
      }
    }
  }
  scene_.setSceneRect(scene_.itemsBoundingRect().adjusted(-35,-25,55,30));
  if (preserveView) centerOn(previousCenter);
  else {
    resetTransform();
    fitInView(scene_.sceneRect(),Qt::KeepAspectRatio);
    // При первом показе вкладка может ещё не иметь окончательного размера.
    // Не уменьшаем чертёж до неразборчивого масштаба: остальные этажи доступны
    // прокруткой и перетаскиванием холста.
    const qreal fitted = transform().m11();
    if (fitted > 0 && fitted < 0.85) {
      scale(0.85/fitted, 0.85/fitted);
      const qreal top = scene_.sceneRect().top();
      centerOn(scene_.sceneRect().center().x(),
               top + viewport()->height()/(2*transform().m11()));
    }
  }
  hasScheme_ = true;
}
