#pragma once

#include "mohr-frame/src/bridge.rs.h"
#include <QGraphicsView>
#include <QGraphicsScene>
#include <QColor>

// Показывает расчётные участки отдельно от исходной балки. Условные опоры
// существуют только на этом чертеже и не попадают в расчётную модель.
class FloorSchemeView final : public QGraphicsView {
public:
  explicit FloorSchemeView(QWidget *parent = nullptr);
  void setScheme(const QVector<mohr::NodeDto> &nodes,
                 const QVector<mohr::RodDto> &rods,
                 const QVector<mohr::PointLoadDto> &pointLoads,
                 const QVector<mohr::FloorSegmentDto> &segments,
                 const QVector<mohr::FloorHingeDto> &hinges,
                 const QVector<mohr::ReactionDto> &reactions,
                 bool fromRight, bool pinOnRight, bool reactionActual, int decimals,
                 const QColor &background, const QColor &foreground,
                 const QColor &supports, const QColor &loads,
                 const QColor &reactionsColor);
protected:
  void wheelEvent(QWheelEvent *event) override;
private:
  QGraphicsScene scene_;
  bool hasScheme_ = false;
};
