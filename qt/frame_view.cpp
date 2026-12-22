#include "frame_view.h"
#include "mohr-frame/src/bridge.rs.h"

#include <QGraphicsEllipseItem>
#include <QGraphicsItemGroup>
#include <QGraphicsLineItem>
#include <QGraphicsPathItem>
#include <QGraphicsSceneHoverEvent>
#include <QGraphicsTextItem>
#include <QWheelEvent>
#include <QShowEvent>
#include <QElapsedTimer>
#include <QFontMetricsF>
#include <QPainter>
#include <QBuffer>
#include <QImage>
#include <QPainterPathStroker>
#include <QToolTip>
#include <algorithm>
#include <cmath>
#include <limits>
#include <utility>

static QPointF normalized(QPointF p) {
  const double length = std::hypot(p.x(), p.y());
  return length > 1e-12 ? p / length : QPointF(0, 0);
}

// Ордината хранит координату точки эпюры как позицию самого элемента.
// Смещение текста находится внутри элемента и всегда измеряется в пикселях.
class DiagramValueItem final : public QGraphicsItem {
public:
  DiagramValueItem(const QPointF &point, const QString &text, const QColor &color,
                   const QPointF &outward, bool report = false)
      : text_(text), color_(color) {
    if (report) font_.setPointSize(16);
    setPos(point);
    setFlag(ItemIgnoresTransformations);
    setZValue(30);
    const QFontMetricsF metrics(font_);
    baseline_ = outward * (report ? 52 : 42) + QPointF(-metrics.horizontalAdvance(text_) / 2,
                                        metrics.ascent() / 2);
    bounds_ = metrics.boundingRect(text_).translated(baseline_).adjusted(-2, -2, 2, 2);
  }
  QRectF boundingRect() const override { return bounds_; }
  void paint(QPainter *painter, const QStyleOptionGraphicsItem *, QWidget *) override {
    painter->setFont(font_);
    painter->setPen(color_);
    painter->drawText(baseline_, text_);
  }
private:
  QString text_;
  QColor color_;
  QFont font_ = QFont("Arial", 10);
  QPointF baseline_;
  QRectF bounds_;
};

// Имя узла остаётся привязанным к геометрической точке. Только отступ текста
// измеряется в пикселях, поэтому при изменении масштаба подпись не «плавает».
class DiagramNodeNameItem final : public QGraphicsItem {
public:
  DiagramNodeNameItem(const QPointF &point, QString text, const QColor &color, bool report)
      : text_(std::move(text)), color_(color) {
    if (report) font_.setPointSize(16);
    setPos(point);
    setFlag(ItemIgnoresTransformations);
    setAcceptedMouseButtons(Qt::NoButton);
    setZValue(31);
  }
  qreal textWidth() const { return QFontMetricsF(font_).horizontalAdvance(text_); }
  qreal textHeight() const { return QFontMetricsF(font_).height(); }
  void setOffset(const QPointF &offset) {
    prepareGeometryChange();
    offset_ = offset;
  }
  QRectF boundingRect() const override {
    return QRectF(offset_, QSizeF(textWidth(), textHeight())).adjusted(-2, -2, 2, 2);
  }
  void paint(QPainter *painter, const QStyleOptionGraphicsItem *, QWidget *) override {
    painter->setFont(font_);
    painter->setPen(color_);
    painter->drawText(offset_ + QPointF(0, QFontMetricsF(font_).ascent()), text_);
  }
private:
  QString text_;
  QColor color_;
  QFont font_ = QFont("Arial", 10);
  QPointF offset_;
};

struct DiagramHoverSample {
  QPointF point;
  double t;
  double value;
};

static QString diagramNumber(double value, int decimals, bool educationalRounding) {
  if (educationalRounding)
    return QString::number(std::abs(value) < 0.005 ? 0.0 : value, 'f', 2);
  const double halfUnit = 0.5 * std::pow(10.0, -decimals);
  return value != 0.0 && std::abs(value) < halfUnit
    ? QString::number(value, 'g', 5)
    : QString::number(value, 'f', decimals);
}

class DiagramCurveItem final : public QGraphicsPathItem {
public:
  DiagramCurveItem(const QPainterPath &path, QVector<DiagramHoverSample> samples,
                   QString rod, QString field, double length, bool localAxisFromEnd,
                   int decimals, bool educationalRounding,
                   std::function<double(double)> exactValue)
      : QGraphicsPathItem(path), samples_(std::move(samples)), rod_(std::move(rod)),
        field_(std::move(field)), length_(length), localAxisFromEnd_(localAxisFromEnd),
        decimals_(decimals), educationalRounding_(educationalRounding),
        exactValue_(std::move(exactValue)) {
    setAcceptHoverEvents(true);
    setAcceptedMouseButtons(Qt::NoButton);
    setZValue(5);
  }

  QPainterPath shape() const override {
    QPainterPathStroker hitArea;
    hitArea.setWidth(12.0);
    return hitArea.createStroke(path());
  }

protected:
  void hoverMoveEvent(QGraphicsSceneHoverEvent *event) override {
    double bestDistance = std::numeric_limits<double>::infinity();
    double t = 0.0, value = 0.0;
    for (int i = 1; i < samples_.size(); ++i) {
      const auto &left = samples_[i-1], &right = samples_[i];
      const QPointF step = right.point - left.point;
      const double squaredLength = QPointF::dotProduct(step, step);
      const double fraction = squaredLength > 1e-12
        ? std::clamp(QPointF::dotProduct(event->pos()-left.point, step) / squaredLength,
                     0.0, 1.0)
        : 0.0;
      const QPointF nearest = left.point + step*fraction;
      const QPointF offset = event->pos() - nearest;
      const double squaredDistance = QPointF::dotProduct(offset, offset);
      if (squaredDistance >= bestDistance) continue;
      bestDistance = squaredDistance;
      t = left.t + (right.t-left.t)*fraction;
      value = left.value + (right.value-left.value)*fraction;
    }
    if (std::isfinite(bestDistance)) {
      if (exactValue_) {
        const double exact = exactValue_(t);
        if (std::isfinite(exact)) value = exact;
      }
      const double x = (localAxisFromEnd_ ? 1.0-t : t)*length_;
      QToolTip::showText(event->screenPos(),
        QString("%1 · %2\nx = %3\n%2 = %4")
          .arg(rod_, field_, QString::number(x, 'f', educationalRounding_ ? 2 : decimals_),
               diagramNumber(value, decimals_, educationalRounding_)));
    }
    QGraphicsPathItem::hoverMoveEvent(event);
  }

  void hoverLeaveEvent(QGraphicsSceneHoverEvent *event) override {
    QToolTip::hideText();
    QGraphicsPathItem::hoverLeaveEvent(event);
  }

private:
  QVector<DiagramHoverSample> samples_;
  QString rod_;
  QString field_;
  double length_;
  bool localAxisFromEnd_;
  int decimals_;
  bool educationalRounding_;
  std::function<double(double)> exactValue_;
};

FrameView::FrameView(QWidget *parent) : QGraphicsView(parent) {
  setScene(&scene_);
  setRenderHints(QPainter::Antialiasing | QPainter::TextAntialiasing);
  setBackgroundBrush(colors_.canvas);
  setDragMode(QGraphicsView::ScrollHandDrag);
  setMouseTracking(true);
  viewport()->setMouseTracking(true);
  setTransformationAnchor(QGraphicsView::AnchorUnderMouse);
  connect(&scene_, &QGraphicsScene::selectionChanged, this, [this] {
    auto items = scene_.selectedItems();
    if (!items.isEmpty())
      emit objectSelected(items.first()->data(0).toBool(), items.first()->data(1).toInt());
  });
}

void FrameView::setModel(const QVector<QPointF> &nodes, const QStringList &names,
                         const QVector<QPair<int, int>> &rods, const QStringList &rodNames) {
  if (nodes_.isEmpty() && !nodes.isEmpty()) fitPending_ = true;
  nodes_ = nodes; nodeNames_ = names; rods_ = rods; rodNames_ = rodNames;
  if (!batching_) redraw();
}
void FrameView::setHingeNodes(const QVector<bool> &hinges) {
  hingeNodes_ = hinges;
  if (!batching_) redraw();
}
void FrameView::setCutRods(const QVector<bool> &cuts, bool showUnitForces) {
  cutRods_ = cuts;
  showCutUnitForces_ = showUnitForces;
  if (!batching_) redraw();
}
void FrameView::setDiagram(const QVector<mohr::CurvePointDto> &points, const QString &title,
                            const QColor &color, int decimals) {
  diagram_ = points; diagramTitle_ = title; diagramColor_ = color; decimals_ = decimals;
  if (!batching_) redraw();
}
void FrameView::setDiagramValueProvider(std::function<double(int, double)> provider) {
  diagramValueProvider_ = std::move(provider);
  if (!batching_) redraw();
}
void FrameView::setReactions(const QVector<mohr::ReactionDto> &reactions, bool actual, int decimals) {
  reactions_ = reactions; actualReactions_ = actual; decimals_ = decimals;
  if (!batching_) redraw();
}
void FrameView::setLoads(const QVector<mohr::NodeDto> &nodes,
                         const QVector<mohr::RodDto> &rods) {
  loadsNodes_ = nodes; loadsRods_ = rods; if (!batching_) redraw();
}
void FrameView::setPointLoads(const QVector<mohr::PointLoadDto> &loads) {
  pointLoads_ = loads; if (!batching_) redraw();
}
void FrameView::setMotions(const QVector<mohr::MotionDto> &motions) {
  motions_ = motions; if (!batching_) redraw();
}
void FrameView::setTemperatures(const QVector<mohr::RodDto> &rods) {
  temperatures_ = rods; if (!batching_) redraw();
}
void FrameView::setDiagramHeight(double height) { diagramHeight_ = height; if (!batching_) redraw(); }
void FrameView::setEducationalRounding(bool enabled) {
  educationalRounding_ = enabled;
  if (!batching_) redraw();
}
void FrameView::setShowValues(bool visible) { showValues_ = visible; if (!batching_) redraw(); }
void FrameView::setShowDimensions(bool visible) { showDimensions_ = visible; if (!batching_) redraw(); }
void FrameView::setDiagramOnly(bool enabled) { diagramOnly_ = enabled; if (!batching_) redraw(); }
void FrameView::setShowLoadsOnDiagram(bool enabled) {
  showLoadsOnDiagram_ = enabled;
  if (!batching_) redraw();
}
void FrameView::setLocalAxisDirections(const QVector<bool> &fromEnd) {
  localAxisFromEnd_ = fromEnd;
  if (!batching_) redraw();
}
void FrameView::setShowLocalAxes(bool enabled) {
  showLocalAxes_ = enabled;
  if (!batching_) redraw();
}
void FrameView::setUseLocalAxesForDiagram(bool enabled) {
  useLocalAxesForDiagram_ = enabled;
  if (!batching_) redraw();
}
void FrameView::setDiagramPositiveAlongLocalY(bool enabled) {
  diagramPositiveAlongLocalY_ = enabled;
  if (!batching_) redraw();
}
void FrameView::setZoom(double value) {
  if (!std::isfinite(value) || value < 0.05 || value > 40.0) return;
  fitPending_ = false;
  resetTransform(); scale(value, value);
}
void FrameView::setColors(const ViewColors &colors) {
  colors_ = colors;
  diagramColor_ = colors.diagrams;
  setBackgroundBrush(colors.canvas);
  if (!batching_) redraw();
}
void FrameView::setReportMode(bool enabled) {
  reportMode_ = enabled;
  if (!batching_) redraw();
}
QByteArray FrameView::renderReportPng() {
  // Render the same QGraphicsScene used by the on-screen diagram. The report
  // has a light paper palette, but positions and ordinate labels come from
  // FrameView::redraw rather than a second diagram implementation.
  QImage image(1500, 975, QImage::Format_RGB32);
  image.fill(colors_.canvas);
  QPainter painter(&image);
  painter.setRenderHint(QPainter::Antialiasing);
  painter.setRenderHint(QPainter::TextAntialiasing);
  scene_.render(&painter, QRectF(0, 0, image.width(), image.height()),
                scene_.sceneRect(), Qt::KeepAspectRatio);
  painter.end();
  QByteArray png;
  QBuffer buffer(&png);
  if (!buffer.open(QIODevice::WriteOnly) || !image.save(&buffer, "PNG"))
    return {};
  return png;
}
void FrameView::resetView() {
  fitPending_ = true; redraw();
}
void FrameView::wheelEvent(QWheelEvent *event) {
  const double factor = std::pow(1.0015, event->angleDelta().y());
  if (event->modifiers() & Qt::ShiftModifier) {
    diagramHeight_ = std::clamp(diagramHeight_ * factor, 0.05, 20.0);
    redraw();
  } else {
    if (zoom() * factor >= 0.05 && zoom() * factor <= 40.0)
      scale(factor, factor);
  }
  event->accept();
}
void FrameView::mouseDoubleClickEvent(QMouseEvent *event) {
  resetView();
  event->accept();
}
void FrameView::showEvent(QShowEvent *event) {
  QGraphicsView::showEvent(event);
  if (fitPending_ && !scene_.items().isEmpty()) {
    fitInView(scene_.sceneRect(), Qt::KeepAspectRatio);
    fitPending_ = false;
  }
}
QPointF FrameView::screenPoint(int node) const {
  return node >= 0 && node < nodes_.size() ? QPointF(nodes_[node].x() * 110, -nodes_[node].y() * 110)
                                           : QPointF();
}
void FrameView::addLabel(const QPointF &point, const QString &text, const QColor &color,
                         const QPointF &offset) {
  auto *item = scene_.addText(text);
  item->setDefaultTextColor(color);
  item->setFlag(QGraphicsItem::ItemIgnoresTransformations);
  item->setZValue(30);
  for (int attempt = 0; attempt < 9; ++attempt) {
    const int row = (attempt + 1) / 2;
    const int shift = attempt == 0 ? 0 : (attempt % 2 ? -1 : 1) * row * 20;
    item->setPos(point + offset + QPointF(0, shift));
    const QRectF box = item->sceneBoundingRect().adjusted(-3, -2, 3, 2);
    bool overlapsText = false;
    for (auto *other : scene_.items(box)) {
      if (other != item && other->type() == QGraphicsTextItem::Type) {
        overlapsText = true;
        break;
      }
    }
    if (!overlapsText) break;
  }
}
void FrameView::addDiagramLabel(const QPointF &point, const QPointF &outward,
                                const QString &text) {
  scene_.addItem(new DiagramValueItem(point, text, diagramColor_, outward, reportMode_));
}
void FrameView::addDiagramNodeName(const QPointF &point, const QString &text) {
  if (text.isEmpty()) return;
  auto *item = new DiagramNodeNameItem(point, text, colors_.frame, reportMode_);
  scene_.addItem(item);
  const qreal width = item->textWidth(), height = item->textHeight();
  const QPointF positions[] = {
    {11, -height-8}, {-width-11, -height-8},
    {11, 8}, {-width-11, 8}
  };
  qreal bestPenalty = std::numeric_limits<qreal>::infinity();
  QPointF best = positions[0];
  for (const QPointF &offset : positions) {
    item->setOffset(offset);
    const QRectF candidate = item->deviceTransform(viewportTransform())
                               .mapRect(item->boundingRect());
    qreal penalty = 0;
    for (auto *other : scene_.items()) {
      if (other == item) continue;
      if (other->type() != QGraphicsTextItem::Type &&
          dynamic_cast<DiagramValueItem*>(other) == nullptr &&
          dynamic_cast<DiagramNodeNameItem*>(other) == nullptr) continue;
      const QRectF occupied = other->deviceTransform(viewportTransform())
                              .mapRect(other->boundingRect()).adjusted(-3,-3,3,3);
      const QRectF overlap = candidate.intersected(occupied);
      penalty += overlap.width()*overlap.height();
    }
    if (penalty < bestPenalty) { bestPenalty = penalty; best = offset; }
    if (penalty == 0) break;
  }
  item->setOffset(best);
}
void FrameView::addArrow(const QPointF &start, const QPointF &end,
                         const QColor &color, const QString &label) {
  QPen pen(color, 2.5);
  pen.setCosmetic(true);
  scene_.addLine(QLineF(start, end), pen);
  const QPointF u = normalized(end - start);
  const QPointF n(-u.y(), u.x());
  scene_.addLine(QLineF(end, end - u * 11 + n * 5), pen);
  scene_.addLine(QLineF(end, end - u * 11 - n * 5), pen);
  if (!label.isEmpty())
    scene_.addItem(new DiagramValueItem(start, label, color, normalized(start-end)));
}

void FrameView::addMoment(const QPointF &point, double value, const QColor &color,
                          const QString &name, bool magnitudeOnly) {
  auto *anchor = new QGraphicsItemGroup;
  anchor->setFlag(QGraphicsItem::ItemIgnoresTransformations);
  anchor->setPos(point);
  anchor->setZValue(20);
  scene_.addItem(anchor);
  constexpr double radius = 20.0;
  constexpr double pi = 3.141592653589793;
  const double begin = value > 0 ? -120.0 : 120.0;
  const double sweep = value > 0 ? 240.0 : -240.0;
  auto at = [&](double degrees) {
    const double radians = degrees * pi / 180.0;
    return QPointF(radius * std::cos(radians), -radius * std::sin(radians));
  };
  QPainterPath path(at(begin));
  for (int step = 1; step <= 24; ++step)
    path.lineTo(at(begin + sweep * step / 24.0));
  auto *arc = new QGraphicsPathItem(path, anchor);
  arc->setPen(QPen(color, 2.5));
  const QPointF tip = at(begin + sweep);
  const QPointF tangent = normalized(tip - at(begin + sweep * 23.0 / 24.0));
  const QPointF side(-tangent.y(), tangent.x());
  auto *arrowA = new QGraphicsLineItem(QLineF(tip, tip - tangent*11 + side*5), anchor);
  auto *arrowB = new QGraphicsLineItem(QLineF(tip, tip - tangent*11 - side*5), anchor);
  arrowA->setPen(QPen(color, 2.5));
  arrowB->setPen(QPen(color, 2.5));
  const QString number = QString::number(magnitudeOnly ? std::abs(value) : value, 'f', decimals_);
  auto *label = new QGraphicsTextItem(QString("%1=%2").arg(name, number), anchor);
  label->setDefaultTextColor(color);
  label->setPos(27, -36);
}

void FrameView::redraw() {
  QElapsedTimer elapsed;
  elapsed.start();
  QToolTip::hideText();
  scene_.clear();
  const QColor loadColor = colors_.loads;
  QPointF center;
  for (const auto &node : nodes_) center += QPointF(node.x()*110, -node.y()*110);
  if (!nodes_.isEmpty()) center /= nodes_.size();
  const QPen memberPen(colors_.frame, 2.5);
  for (int i = 0; i < rods_.size(); ++i) {
    const auto [a, b] = rods_[i];
    if (a < 0 || b < 0 || a >= nodes_.size() || b >= nodes_.size()) continue;
    const QPointF start = screenPoint(a), end = screenPoint(b);
    const bool cut = i < cutRods_.size() && cutRods_[i];
    QPen pen = cut ? QPen(colors_.dimensions, 1.7, Qt::DashLine) : memberPen;
    pen.setCosmetic(true);
    auto *item = scene_.addLine(QLineF(start, end), pen);
    item->setFlag(QGraphicsItem::ItemIsSelectable);
    item->setData(0, true); item->setData(1, i);
    item->setZValue(3);
    if (!diagramOnly_ && !showLocalAxes_)
      addLabel((start + end) / 2,
        rodNames_.value(i) + (cut ? tr(" (разрезан)") : QString()),
        cut ? colors_.dimensions : colors_.secondary, QPointF(5, -27));
    if (cut && showCutUnitForces_ && !diagramOnly_) {
      const QPointF axis = normalized(end - start);
      addArrow(start - axis * 42, start - axis * 8, colors_.loads, "1");
      addArrow(end + axis * 42, end + axis * 8, colors_.loads, "1");
    }
    if (showDimensions_) {
      const QPointF unit = normalized(end-start);
      QPointF normal(-unit.y(), unit.x());
      const QPointF middle = (start+end)/2;
      if (QPointF::dotProduct(normal, middle-center) < 0) normal = -normal;
      const QColor gray = colors_.dimensions;
      const QPen dimensionPen(gray, 1);
      const QPointF ds = start+normal*36, de = end+normal*36;
      scene_.addLine(QLineF(start+normal*8, start+normal*44), dimensionPen);
      scene_.addLine(QLineF(end+normal*8, end+normal*44), dimensionPen);
      scene_.addLine(QLineF(ds,de), dimensionPen);
      const QPointF tick = normalized(unit+normal)*7;
      scene_.addLine(QLineF(ds-tick,ds+tick), dimensionPen);
      scene_.addLine(QLineF(de-tick,de+tick), dimensionPen);
      auto *label = scene_.addText(QString::number(std::hypot(
        nodes_[b].x()-nodes_[a].x(), nodes_[b].y()-nodes_[a].y()), 'f', 2));
      label->setDefaultTextColor(gray);
      label->setFont(QFont("OpenGost Type A", 11));
      label->setFlag(QGraphicsItem::ItemIgnoresTransformations);
      label->setPos(middle+normal*42-QPointF(10,10));
    }
    if (i < loadsRods_.size()) {
      const auto &r = loadsRods_[i];
      if (!diagramOnly_ && (std::abs(r.qx) > 1e-10 || std::abs(r.qy) > 1e-10)) {
        const QPointF load(r.qx, -r.qy), direction = normalized(load);
        QPen spine(loadColor, 2.5);
        spine.setCosmetic(true);
        scene_.addLine(QLineF(start-direction*35, end-direction*35), spine);
        const int count = std::clamp(static_cast<int>(QLineF(start,end).length()/45), 2, 12);
        for (int j = 0; j <= count; ++j) {
          const QPointF p = start + (end-start)*(static_cast<double>(j)/count);
          addArrow(p - direction*35, p, loadColor, QString());
        }
        QString qLabel;
        if (std::abs(r.qx) > 1e-10) qLabel = QString("qX=%1").arg(r.qx);
        if (std::abs(r.qy) > 1e-10) {
          if (!qLabel.isEmpty()) qLabel += ", ";
          qLabel += QString("qY=%1").arg(r.qy);
        }
        scene_.addItem(new DiagramValueItem((start+end)/2 - direction*35,
          qLabel, loadColor, QPointF(0, -1)));
      }
    }
  }
  if (showLocalAxes_) for (int i = 0; i < rods_.size(); ++i) {
    const auto [a, b] = rods_[i];
    if (a < 0 || b < 0 || a >= nodes_.size() || b >= nodes_.size()) continue;
    const bool reverse = i < localAxisFromEnd_.size() && localAxisFromEnd_[i];
    const QPointF start = screenPoint(reverse ? b : a);
    const QPointF end = screenPoint(reverse ? a : b);
    const QPointF x = normalized(end - start);
    const QPointF y(x.y(), -x.x()); // физическая +Y: поворот +X против часовой стрелки
    const QPointF origin = start + (end - start) * 0.38;
    addArrow(origin, origin + x * 42, colors_.reactions, QString());
    addArrow(origin, origin + y * 34, colors_.supports, QString());
    addLabel(origin + x * 42, "x", colors_.reactions, QPointF(2, -18));
    addLabel(origin + y * 34, "y", colors_.supports, QPointF(3, -18));
  }
  for (int i = 0; i < nodes_.size(); ++i) {
    const QPointF p = screenPoint(i);
    const bool epureView = diagramOnly_ || !diagram_.isEmpty();
    const bool hinge = i < hingeNodes_.size() && hingeNodes_[i];
    const qreal radius = hinge ? 8.0 : epureView ? 3.0 : 5.0;
    auto *dot = scene_.addEllipse(-radius, -radius, 2*radius, 2*radius,
      QPen(colors_.frame, hinge ? 2.0 : 1.5),
      QBrush(hinge || !epureView ? colors_.canvas : colors_.frame));
    dot->setPos(p);
    if (epureView) dot->setFlag(QGraphicsItem::ItemIgnoresTransformations);
    dot->setFlag(QGraphicsItem::ItemIsSelectable);
    dot->setData(0, false); dot->setData(1, i);
    dot->setZValue(10);
    if (!epureView) addLabel(p, nodeNames_.value(i), colors_.frame);
  }
  // Для N/Q положительная ордината идёт по местной +Y.
  // M сохраняет принятое отображение на растянутой стороне.
  if (!diagram_.isEmpty()) {
    double peak = 0;
    for (const auto &p : diagram_) peak = std::max(peak, std::abs(p.value));
    const double factor = peak > 0.0 ? 80 * diagramHeight_ / peak : 0;
    int cursor = 0;
    while (cursor < diagram_.size()) {
      const int rod = static_cast<int>(diagram_[cursor].rod_index);
      if (rod < 0 || rod >= rods_.size()) { ++cursor; continue; }
      const auto [a, b] = rods_[rod];
      if (a < 0 || b < 0 || a >= nodes_.size() || b >= nodes_.size()) { ++cursor; continue; }
      const QPointF start = screenPoint(a), end = screenPoint(b);
      const QPointF u = normalized(end - start);
      const QPointF oldNormal = useLocalAxesForDiagram_ &&
        rod < localAxisFromEnd_.size() && localAxisFromEnd_[rod]
        ? QPointF(u.y(), -u.x()) : QPointF(-u.y(), u.x());
      const QPointF normal = diagramPositiveAlongLocalY_ ? -oldNormal : oldNormal;
      QPainterPath path;
      QVector<DiagramHoverSample> hoverSamples;
      bool begun = false;
      QPointF first, last;
      while (cursor < diagram_.size() && static_cast<int>(diagram_[cursor].rod_index) == rod) {
        const auto &value = diagram_[cursor++];
        const QPointF base = start + (end - start) * value.t;
        const QPointF p = base + normal * value.value * factor;
        hoverSamples.append({p, value.t, value.value});
        if (!begun) { path.moveTo(p); first = p; begun = true; }
        else path.lineTo(p);
        last = p;
        const bool characteristic = std::abs(value.t) < 1e-9 ||
          std::abs(value.t - 0.5) < 1e-9 || std::abs(value.t - 1.0) < 1e-9;
        if (showValues_ && characteristic && (!reportMode_ || value.value != 0.0)) {
          scene_.addEllipse(p.x()-2, p.y()-2, 4, 4, QPen(diagramColor_), QBrush(diagramColor_));
          const QPointF outward = value.value < 0 ? -normal : normal;
          addDiagramLabel(p, outward, diagramNumber(value.value, decimals_, educationalRounding_));
        }
      }
      if (begun) {
        const double length = std::hypot(nodes_[b].x()-nodes_[a].x(),
                                         nodes_[b].y()-nodes_[a].y());
        const bool reversed = rod < localAxisFromEnd_.size() && localAxisFromEnd_[rod];
        auto *line = new DiagramCurveItem(path, std::move(hoverSamples),
          rodNames_.value(rod), diagramTitle_, length, reversed, decimals_, educationalRounding_,
          [this, rod](double t) {
            return diagramValueProvider_ ? diagramValueProvider_(rod, t)
              : std::numeric_limits<double>::quiet_NaN();
          });
        line->setPen(QPen(diagramColor_, 2));
        scene_.addItem(line);
        scene_.addLine(QLineF(start, first), QPen(diagramColor_, 1.2));
        scene_.addLine(QLineF(end, last), QPen(diagramColor_, 1.2));
      }
    }
  }
  for (const auto &node : loadsNodes_) {
    const int index = static_cast<int>(node.index);
    if (index < 0 || index >= nodes_.size()) continue;
    const QPointF p = screenPoint(index);
    if (!diagramOnly_ && node.support != 0) {
      const QColor blue = colors_.supports;
      if (node.support == 1) {
        scene_.addLine(QLineF(p + QPointF(-4,-19), p + QPointF(-4,19)), QPen(blue,3));
        for (int h = 0; h < 4; ++h)
          scene_.addLine(QLineF(p + QPointF(-4,-15+h*10), p + QPointF(-13,-22+h*10)), QPen(blue));
      } else {
        // МКЭ задаёт угол нормали в глобальных координатах (+Y вверх).
        // Основание опоры находится со стороны, противоположной нормали.
        const double angle = (node.support == 2 ? 90.0 : node.normal_deg)
                             * std::acos(-1.0) / 180.0;
        const QPointF away(-std::cos(angle), std::sin(angle));
        const QPointF along(away.y(), -away.x());
        const auto at = [p, away, along](double x, double y) {
          return p + along * x + away * y;
        };
        const auto ground = [this, &at, &blue](double distance) {
          scene_.addLine(QLineF(at(-17, distance), at(17, distance)), QPen(blue, 2));
          for (double x : {-12.0, -6.0, 0.0, 6.0, 12.0})
            scene_.addLine(QLineF(at(x, distance), at(x-5, distance+6)), QPen(blue));
        };
        if (node.support == 4) {
          scene_.addLine(QLineF(at(-8, 5), at(8, 5)), QPen(blue, 3));
          scene_.addLine(QLineF(at(-8, 5), at(-8, 13)), QPen(blue, 2));
          scene_.addLine(QLineF(at(8, 5), at(8, 13)), QPen(blue, 2));
          ground(15);
        } else {
          scene_.addPolygon(QPolygonF({at(0, 3), at(-11, 15), at(11, 15)}), QPen(blue, 2));
          if (node.support == 3) {
            for (double x : {-6.0, 6.0})
              scene_.addEllipse(QRectF(at(x, 18) - QPointF(3, 3), QSizeF(6, 6)), QPen(blue));
            ground(22);
          } else {
            ground(16);
          }
        }
      }
    }
    if ((!diagramOnly_ || showLoadsOnDiagram_) && std::abs(node.fx) > 1e-10)
      addArrow(p - QPointF(node.fx > 0 ? 55 : -55, 0), p,
               loadColor, QString("Fx=%1").arg(node.fx));
    if ((!diagramOnly_ || showLoadsOnDiagram_) && std::abs(node.fy) > 1e-10)
      addArrow(p + QPointF(0, node.fy > 0 ? 55 : -55), p,
               loadColor, QString("Fy=%1").arg(node.fy));
    if ((!diagramOnly_ || showLoadsOnDiagram_) && std::abs(node.mz) > 1e-10)
      addMoment(p, node.mz, loadColor, "Mz");
  }
  if (!diagramOnly_) for (const auto &load : pointLoads_) {
    const int rod = static_cast<int>(load.rod);
    if (rod < 0 || rod >= rods_.size()) continue;
    const auto [a,b] = rods_[rod];
    const QPointF p = screenPoint(a) + (screenPoint(b)-screenPoint(a))*load.xi;
    const QPointF direction = normalized(QPointF(load.fx, -load.fy));
    if (std::hypot(load.fx, load.fy) > 1e-10)
      addArrow(p-direction*40, p, loadColor,
               QString("F=(%1;%2)").arg(load.fx).arg(load.fy));
    if (std::abs(load.mz) > 1e-10)
      addMoment(p, load.mz, loadColor, "Mz");
  }
  if (!diagramOnly_) for (const auto &motion : motions_) {
    if (static_cast<int>(motion.node) >= nodes_.size()) continue;
    if (std::abs(motion.displacement) < 1e-10) continue;
    const QPointF p = screenPoint(motion.node);
    QPointF axis;
    if (motion.direction == 0) axis = QPointF(1,0);
    if (motion.direction == 1) axis = QPointF(0,-1);
    if (motion.direction == 3) {
      const double radians = motion.normal_deg * 3.141592653589793 / 180.0;
      axis = QPointF(std::cos(radians), -std::sin(radians));
    }
    if (motion.direction == 2) {
      addMoment(p, motion.displacement, colors_.motions, "cφ");
    } else {
      const QPointF direction = axis * (motion.displacement > 0 ? 1 : -1);
      addArrow(p + direction*15, p + direction*62, colors_.motions, QString());
      const QString component = motion.direction == 0 ? "cX" : motion.direction == 1 ? "cY" : "cN";
      addLabel(p + direction*62,
        QString("%1=%2").arg(component).arg(motion.displacement, 0, 'f', decimals_),
        colors_.motions, QPointF(8, -24));
    }
  }
  if (!diagramOnly_) for (const auto &r : temperatures_) {
    if (!r.has_temperature || static_cast<int>(r.index) >= rods_.size()) continue;
    const auto [a,b] = rods_[r.index];
    const QPointF start = screenPoint(a), end = screenPoint(b);
    const QPointF u = normalized(end-start), normal(-u.y(),u.x());
    const QPointF middle = (start+end)/2;
    addLabel(middle-normal*28, QString("t₁=%1").arg(r.t_upper),
      colors_.temperatures, QPointF(0,-12));
    addLabel(middle+normal*28, QString("t₂=%1").arg(r.t_lower),
      colors_.temperatures, QPointF(0,-12));
    addLabel(middle, QString("Δt=%1, t₀=%2")
      .arg(std::abs(r.t_upper-r.t_lower)).arg((r.t_upper+r.t_lower)/2),
      colors_.temperatures, QPointF(18,20));
  }
  if (!diagramOnly_) for (const auto &r : reactions_) {
    if (static_cast<int>(r.node_index) >= nodes_.size()) continue;
    const QPointF p = screenPoint(static_cast<int>(r.node_index));
    const auto arrow = [this, p](double signedValue, QPointF axis, const QString &name) {
      if (std::abs(signedValue) < 1e-10) return;
      const double direction = actualReactions_ ? (signedValue > 0 ? 1 : -1) : 1;
      const double labelValue = actualReactions_ ? std::abs(signedValue) : signedValue;
      const QPointF start = p + axis * direction * 18;
      const QPointF end = p + axis * direction * 76;
      addArrow(start, end, colors_.reactions, QString());
      const QPointF labelOffset = std::abs(axis.x()) > 0.5
        ? QPointF(direction > 0 ? 3 : -82, -30)
        : QPointF(12, direction > 0 ? -14 : -12);
      addLabel(end, QString("%1=%2").arg(name).arg(labelValue, 0, 'f', decimals_),
               colors_.reactions, labelOffset);
    };
    arrow(r.x, QPointF(1, 0), "Rx");
    arrow(r.y, QPointF(0, -1), "Ry");
    if (std::abs(r.mz) > 1e-10)
      addMoment(p, r.mz, colors_.reactions, "M", actualReactions_);
  }
  if (diagramOnly_ || !diagram_.isEmpty())
    for (int i = 0; i < nodes_.size(); ++i)
      addDiagramNodeName(screenPoint(i), nodeNames_.value(i));
  QRectF bounds = scene_.itemsBoundingRect().adjusted(-90, -90, 90, 90);
  if (bounds.width() < 100) bounds.adjust(-50, 0, 50, 0);
  if (bounds.height() < 100) bounds.adjust(0, -50, 0, 50);
  scene_.setSceneRect(bounds);
  if (fitPending_ && isVisible()) {
    fitInView(bounds, Qt::KeepAspectRatio);
    fitPending_ = false;
  }
  lastRedrawMs_ = elapsed.nsecsElapsed() / 1.0e6;
}
