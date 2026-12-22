#include "geometry_editor.h"

#include <QAbstractItemView>
#include <QCheckBox>
#include <QComboBox>
#include <QDialogButtonBox>
#include <QAbstractSpinBox>
#include <QFormLayout>
#include <QGroupBox>
#include <QHeaderView>
#include <QHBoxLayout>
#include <QLabel>
#include <QMessageBox>
#include <QPushButton>
#include <QScrollArea>
#include <QSignalBlocker>
#include <QSpinBox>
#include <QSplitter>
#include <QTableWidget>
#include <QVBoxLayout>

#include <algorithm>
#include <cmath>
#include <utility>

namespace {
enum PointColumn { PointName, PointX, PointY, PointSupport, PointNormal, PointFx, PointFy, PointMz };
enum RodColumn { RodName, RodStart, RodEnd, RodHeight, RodHingeStart,
                 RodHingeEnd, RodQx, RodQy, RodEa, RodEi, RodTemperature,
                 RodTUpper, RodTLower };
QString text(const rust::String &value) {
  return QString::fromUtf8(value.data(), static_cast<qsizetype>(value.size()));
}
std::string utf8(const QString &value) {
  const QByteArray bytes = value.toUtf8();
  return std::string(bytes.constData(), static_cast<size_t>(bytes.size()));
}
QString cell(QTableWidget *table, int row, int column) {
  const auto *item = table->item(row, column);
  return item ? item->text().trimmed() : QString();
}
void put(QTableWidget *table, int row, int column, const QString &value) {
  table->setItem(row, column, new QTableWidgetItem(value));
}
QString excelName(int index) {
  QString out;
  do {
    out.prepend(QChar('A' + index % 26));
    index = index / 26 - 1;
  } while (index >= 0);
  return out;
}
bool parseNumber(const QString &value, double &number) {
  bool valid = false;
  number = QString(value).replace(',', '.').toDouble(&valid);
  return valid && std::isfinite(number);
}
void checkCell(QTableWidget *table, int row, int column, bool checked) {
  auto *box = new QCheckBox;
  box->setChecked(checked);
  box->setText(checked ? QObject::tr("Да") : QObject::tr("Нет"));
  box->setStyleSheet("margin-left: 8px;");
  QObject::connect(box, &QCheckBox::toggled, box, [box](bool active) {
    box->setText(active ? QObject::tr("Да") : QObject::tr("Нет"));
  });
  table->setCellWidget(row, column, box);
}
QComboBox *supportCell(QTableWidget *table, int row, int support) {
  auto *box = new QComboBox;
  box->addItems({QObject::tr("Нет"), QObject::tr("Заделка"),
                 QObject::tr("Шарнирно-неподвижная"), QObject::tr("Шарнирно-подвижная"),
                 QObject::tr("Скользящая заделка")});
  box->setCurrentIndex(std::clamp(support, 0, 4));
  table->setCellWidget(row, PointSupport, box);
  return box;
}
QPushButton *rowButton(const QString &label, const QString &hint) {
  auto *button = new QPushButton(label);
  button->setMinimumSize(44, 40);
  button->setToolTip(hint);
  button->setStyleSheet("font-size: 22px; font-weight: bold;");
  return button;
}
}

GeometryEditor::GeometryEditor(mohr::Document &document, QWidget *parent)
    : QDialog(parent), document_(document) {
  setWindowTitle(tr("Табличное задание рамы и загружений"));
  resize(1500, 800);
  auto *outer = new QVBoxLayout(this);
  outer->addWidget(new QLabel(tr("Задайте точки, стержни, опоры и нагрузки в таблицах.")));
  auto *splitter = new QSplitter(Qt::Horizontal);
  outer->addWidget(splitter, 1);
  auto *scroll = new QScrollArea;
  scroll->setWidgetResizable(true);
  splitter->addWidget(scroll);
  auto *editor = new QWidget;
  auto *layout = new QVBoxLayout(editor);
  scroll->setWidget(editor);

  auto *pointGroup = new QGroupBox(tr("1. Точки"));
  auto *pointLayout = new QVBoxLayout(pointGroup);
  auto *pointRow = new QHBoxLayout;
  pointRow->addWidget(new QLabel(tr("Количество точек:")));
  pointCount_ = new QSpinBox;
  pointCount_->setRange(0, 200);
  pointCount_->setButtonSymbols(QAbstractSpinBox::NoButtons);
  pointCount_->setReadOnly(true);
  pointCount_->setFocusPolicy(Qt::NoFocus);
  pointRow->addWidget(pointCount_);
  auto *addPoint = rowButton("+", tr("Добавить точку"));
  auto *removePoint = rowButton(QString::fromUtf8("−"), tr("Удалить выбранную точку"));
  pointRow->addWidget(addPoint);
  pointRow->addWidget(removePoint);
  pointRow->addStretch();
  pointLayout->addLayout(pointRow);
  points_ = new QTableWidget;
  points_->setSelectionBehavior(QAbstractItemView::SelectRows);
  points_->setColumnCount(8);
  points_->setHorizontalHeaderLabels({tr("Точка"), "X", "Y", tr("Опора"),
    tr("Нормаль, °"), "Fx", "Fy", "Mz"});
  points_->horizontalHeader()->setSectionResizeMode(QHeaderView::Interactive);
  points_->horizontalHeader()->setDefaultSectionSize(95);
  points_->setColumnWidth(PointSupport, 190);
  points_->setMinimumHeight(230);
  pointLayout->addWidget(points_);
  connect(addPoint, &QPushButton::clicked, this, [this] {
    if (pointCount_->value() < pointCount_->maximum()) pointCount_->setValue(pointCount_->value() + 1);
  });
  connect(removePoint, &QPushButton::clicked, this, [this] {
    if (points_->currentRow() >= 0) removePointRow(points_->currentRow());
  });
  layout->addWidget(pointGroup);

  auto *rodGroup = new QGroupBox(tr("2. Стержни"));
  auto *rodLayout = new QVBoxLayout(rodGroup);
  auto *rodRow = new QHBoxLayout;
  rodRow->addWidget(new QLabel(tr("Количество стержней:")));
  rodCount_ = new QSpinBox;
  rodCount_->setRange(0, 300);
  rodCount_->setButtonSymbols(QAbstractSpinBox::NoButtons);
  rodCount_->setReadOnly(true);
  rodCount_->setFocusPolicy(Qt::NoFocus);
  rodRow->addWidget(rodCount_);
  auto *addRod = rowButton("+", tr("Добавить стержень"));
  auto *removeRod = rowButton(QString::fromUtf8("−"), tr("Удалить выбранный стержень"));
  rodRow->addWidget(addRod);
  rodRow->addWidget(removeRod);
  rodRow->addStretch();
  rodLayout->addLayout(rodRow);
  rods_ = new QTableWidget;
  rods_->setSelectionBehavior(QAbstractItemView::SelectRows);
  rods_->setColumnCount(13);
  rods_->setHorizontalHeaderLabels({tr("Стержень"), tr("Начало"), tr("Конец"),
    "h", tr("Шарнир в начале"), tr("Шарнир в конце"),
    "qX", "qY", "EA", "EI", tr("Температура"), "t₁", "t₂"});
  rods_->horizontalHeader()->setSectionResizeMode(QHeaderView::Interactive);
  rods_->horizontalHeader()->setDefaultSectionSize(95);
  rods_->setMinimumHeight(250);
  rodLayout->addWidget(rods_);
  connect(addRod, &QPushButton::clicked, this, [this] {
    if (rodCount_->value() < rodCount_->maximum()) rodCount_->setValue(rodCount_->value() + 1);
  });
  connect(removeRod, &QPushButton::clicked, this, [this] {
    if (rods_->currentRow() >= 0) removeRodRow(rods_->currentRow());
  });
  layout->addWidget(rodGroup);
  auto *loadGroup = new QGroupBox(tr("3. Сосредоточенные нагрузки на стержнях"));
  auto *loadLayout = new QVBoxLayout(loadGroup);
  auto *loadRow = new QHBoxLayout;
  loadRow->addWidget(new QLabel(tr("Количество нагрузок:")));
  loadCount_ = new QSpinBox;
  loadCount_->setRange(0, 500);
  loadRow->addWidget(loadCount_);
  loadRow->addStretch();
  loadLayout->addLayout(loadRow);
  loads_ = new QTableWidget;
  loads_->setColumnCount(5);
  loads_->setHorizontalHeaderLabels({tr("Стержень"), "x/L", "Fx", "Fy", "Mz"});
  loads_->horizontalHeader()->setSectionResizeMode(QHeaderView::Interactive);
  loads_->horizontalHeader()->setDefaultSectionSize(100);
  loads_->setMinimumHeight(190);
  loadLayout->addWidget(loads_);
  layout->addWidget(loadGroup);
  layout->addWidget(new QLabel(tr("Имена точек A…Z, AA… создаются автоматически. Имена стержней образуются по концам; их можно изменить вручную. EA=EI=0 означает аналитический режим для статически определимой схемы.")));
  layout->addStretch();

  auto *previewBox = new QGroupBox(tr("Предварительный вид рамы"));
  auto *previewLayout = new QVBoxLayout(previewBox);
  preview_ = new FrameView;
  preview_->setShowDimensions(true);
  previewLayout->addWidget(preview_);
  splitter->addWidget(previewBox);
  splitter->setSizes({1060, 420});

  message_ = new QLabel;
  message_->setStyleSheet("color: #ff7777;");
  outer->addWidget(message_);
  auto *buttons = new QDialogButtonBox(QDialogButtonBox::Ok | QDialogButtonBox::Cancel);
  buttons->button(QDialogButtonBox::Ok)->setText(tr("Применить"));
  outer->addWidget(buttons);
  connect(buttons, &QDialogButtonBox::accepted, this, &GeometryEditor::accept);
  connect(buttons, &QDialogButtonBox::rejected, this, &GeometryEditor::reject);

  updating_ = true;
  const auto nodes = mohr::document_nodes(document_);
  const auto rods = mohr::document_rods(document_);
  originalPointCount_ = static_cast<int>(nodes.size());
  originalRodCount_ = static_cast<int>(rods.size());
  for (int row = 0; row < originalPointCount_; ++row) originalPointIndices_.append(row);
  for (int row = 0; row < originalRodCount_; ++row) originalRodIndices_.append(row);
  pointCount_->setValue(originalPointCount_);
  points_->setRowCount(originalPointCount_);
  for (int row = 0; row < originalPointCount_; ++row) {
    put(points_, row, 0, text(nodes[row].id));
    put(points_, row, 1, QString::number(nodes[row].x, 'g', 15));
    put(points_, row, 2, QString::number(nodes[row].y, 'g', 15));
    auto *support = supportCell(points_, row, nodes[row].support);
    connect(support, &QComboBox::currentIndexChanged, this, [this] { refreshPreview(); });
    for (const auto [column, value] : {
           std::pair{PointNormal, nodes[row].normal_deg}, std::pair{PointFx, nodes[row].fx},
           std::pair{PointFy, nodes[row].fy}, std::pair{PointMz, nodes[row].mz}})
      put(points_, row, column, QString::number(value, 'g', 15));
  }
  rodCount_->setValue(originalRodCount_);
  rods_->setRowCount(originalRodCount_);
  for (int row = 0; row < originalRodCount_; ++row) {
    const auto &rod = rods[row];
    put(rods_, row, 0, text(rod.id));
    put(rods_, row, RodHeight, QString::number(rod.h, 'g', 15));
    checkCell(rods_, row, RodHingeStart, rod.hinge_start);
    checkCell(rods_, row, RodHingeEnd, rod.hinge_end);
    checkCell(rods_, row, RodTemperature, rod.has_temperature);
    for (const auto [column, value] : {
           std::pair{RodQx, rod.qx}, std::pair{RodQy, rod.qy},
           std::pair{RodEa, rod.ea}, std::pair{RodEi, rod.ei},
           std::pair{RodTUpper, rod.t_upper}, std::pair{RodTLower, rod.t_lower}})
      put(rods_, row, column, QString::number(value, 'g', 15));
    const QString expected = (pointName(rod.start).size() == 1 && pointName(rod.end).size() == 1)
      ? pointName(rod.start) + pointName(rod.end)
      : pointName(rod.start) + "-" + pointName(rod.end);
    generatedNames_.append(text(rod.id) == expected);
  }
  updateRodSelectors();
  for (int row = 0; row < originalRodCount_; ++row) {
    endpoint(row, 1)->setCurrentIndex(rods[row].start);
    endpoint(row, 2)->setCurrentIndex(rods[row].end);
    updateGeneratedName(row);
  }
  const auto pointLoads = mohr::document_point_loads(document_);
  originalLoadCount_ = static_cast<int>(pointLoads.size());
  loadCount_->setValue(originalLoadCount_);
  loads_->setRowCount(originalLoadCount_);
  updateLoadSelectors();
  for (int row = 0; row < originalLoadCount_; ++row) {
    qobject_cast<QComboBox*>(loads_->cellWidget(row,0))->setCurrentIndex(pointLoads[row].rod);
    for (const auto [column, value] : {std::pair{1, pointLoads[row].xi},
           std::pair{2, pointLoads[row].fx}, std::pair{3, pointLoads[row].fy},
           std::pair{4, pointLoads[row].mz}})
      put(loads_, row, column, QString::number(value, 'g', 15));
  }
  updating_ = false;
  for (int row = 0; row < originalRodCount_; ++row)
    for (int column : {RodHingeStart, RodHingeEnd, RodTemperature})
      connect(qobject_cast<QCheckBox*>(rods_->cellWidget(row,column)), &QCheckBox::toggled,
              this, [this] { refreshPreview(); });
  connect(pointCount_, &QSpinBox::valueChanged, this, [this](int count) { resizePoints(count); });
  connect(rodCount_, &QSpinBox::valueChanged, this, [this](int count) { resizeRods(count); });
  connect(loadCount_, &QSpinBox::valueChanged, this, [this](int count) { resizeLoads(count); });
  connect(points_, &QTableWidget::itemChanged, this, [this](QTableWidgetItem *item) {
    if (updating_) return;
    if (item->column() == 0) updateRodSelectors();
    refreshPreview();
  });
  connect(rods_, &QTableWidget::itemChanged, this, [this](QTableWidgetItem *item) {
    if (updating_) return;
    if (item->column() == 0 && item->row() < generatedNames_.size())
      generatedNames_[item->row()] = false;
    if (item->column() == 0) updateLoadSelectors();
    refreshPreview();
  });
  connect(loads_, &QTableWidget::itemChanged, this, [this] { if (!updating_) refreshPreview(); });
  refreshPreview();
}

QString GeometryEditor::pointName(int row) const {
  return row >= 0 && row < points_->rowCount() ? cell(points_, row, 0) : QString();
}
QComboBox *GeometryEditor::endpoint(int row, int column) const {
  return qobject_cast<QComboBox*>(rods_->cellWidget(row, column));
}
QString GeometryEditor::generatedRodName(int row) const {
  const auto *start = endpoint(row, 1);
  const auto *end = endpoint(row, 2);
  if (!start || !end || start->currentIndex() < 0 || end->currentIndex() < 0) return {};
  const QString a = pointName(start->currentIndex()), b = pointName(end->currentIndex());
  if (a.isEmpty() || b.isEmpty()) return {};
  return a.size() == 1 && b.size() == 1 ? a + b : a + "-" + b;
}
void GeometryEditor::updateGeneratedName(int row) {
  if (row >= generatedNames_.size() || !generatedNames_[row]) return;
  const QString name = generatedRodName(row);
  if (name.isEmpty()) return;
  const QSignalBlocker block(rods_);
  put(rods_, row, 0, name);
}
void GeometryEditor::updateRodSelectors() {
  const bool wasUpdating = updating_;
  updating_ = true;
  for (int row = 0; row < rods_->rowCount(); ++row) {
    for (int column : {1, 2}) {
      auto *combo = endpoint(row, column);
      const int selected = combo ? combo->currentIndex() : std::min(column-1, points_->rowCount()-1);
      if (!combo) {
        combo = new QComboBox;
        rods_->setCellWidget(row, column, combo);
        connect(combo, &QComboBox::currentIndexChanged, this, [this,combo](int) {
          if (updating_) return;
          for (int current = 0; current < rods_->rowCount(); ++current)
            if (endpoint(current, 1) == combo || endpoint(current, 2) == combo) {
              updateGeneratedName(current);
              break;
            }
          refreshPreview();
        });
      }
      const QSignalBlocker block(combo);
      combo->clear();
      for (int i = 0; i < points_->rowCount(); ++i) combo->addItem(pointName(i));
      combo->setCurrentIndex(std::clamp(selected, -1, combo->count()-1));
    }
    updateGeneratedName(row);
  }
  updating_ = wasUpdating;
  if (loads_) updateLoadSelectors();
}
void GeometryEditor::updateLoadSelectors() {
  if (!loads_) return;
  const bool wasUpdating = updating_;
  updating_ = true;
  for (int row = 0; row < loads_->rowCount(); ++row) {
    auto *combo = qobject_cast<QComboBox*>(loads_->cellWidget(row,0));
    const int selected = combo ? combo->currentIndex() : 0;
    if (!combo) {
      combo = new QComboBox;
      loads_->setCellWidget(row,0,combo);
      connect(combo, &QComboBox::currentIndexChanged, this, [this] { refreshPreview(); });
    }
    const QSignalBlocker block(combo);
    combo->clear();
    for (int rod = 0; rod < rods_->rowCount(); ++rod)
      combo->addItem(cell(rods_,rod,RodName));
    combo->setCurrentIndex(std::clamp(selected, -1, combo->count()-1));
  }
  updating_ = wasUpdating;
}
void GeometryEditor::resizePoints(int count) {
  if (updating_) return;
  const int old = points_->rowCount();
  if (count < old) {
    bool used = false;
    for (int row = 0; row < rods_->rowCount(); ++row)
      used |= endpoint(row,1)->currentIndex() >= count || endpoint(row,2)->currentIndex() >= count;
    for (int row = count; row < old; ++row) {
      const auto *support = qobject_cast<QComboBox*>(points_->cellWidget(row, PointSupport));
      used |= (support && support->currentIndex() != 0)
        || cell(points_,row,PointFx).toDouble() != 0
        || cell(points_,row,PointFy).toDouble() != 0
        || cell(points_,row,PointMz).toDouble() != 0;
    }
    if (used) {
      message_->setText(tr("Сначала уберите стержни, опоры и нагрузки с удаляемых точек."));
      const QSignalBlocker block(pointCount_);
      pointCount_->setValue(old);
      return;
    }
  }
  updating_ = true;
  double maxX = 0;
  for (int row = 0; row < old; ++row) {
    double x = 0;
    if (parseNumber(cell(points_,row,1),x)) maxX = std::max(maxX,x);
  }
  points_->setRowCount(count);
  originalPointIndices_.resize(count);
  for (int row = old; row < count; ++row) {
    originalPointIndices_[row] = -1;
    QString id;
    for (int candidate = 0;; ++candidate) {
      id = excelName(candidate);
      bool taken = false;
      for (int prior = 0; prior < row; ++prior)
        taken |= pointName(prior).compare(id, Qt::CaseInsensitive) == 0;
      if (!taken) break;
    }
    maxX += 2;
    put(points_,row,0,id);
    put(points_,row,1,QString::number(maxX));
    put(points_,row,2,"0");
    auto *support = supportCell(points_, row, 0);
    connect(support, &QComboBox::currentIndexChanged, this, [this] { refreshPreview(); });
    for (int column : {PointNormal, PointFx, PointFy, PointMz})
      put(points_,row,column,column == PointNormal ? "90" : "0");
  }
  updating_ = false;
  updateRodSelectors();
  message_->clear();
  refreshPreview();
}
void GeometryEditor::resizeRods(int count) {
  if (updating_) return;
  const int old = rods_->rowCount();
  if (count > old && points_->rowCount() < 2) {
    message_->setText(tr("Для стержня нужны хотя бы две точки."));
    const QSignalBlocker block(rodCount_);
    rodCount_->setValue(old);
    return;
  }
  if (count < old)
    for (int row = 0; row < loads_->rowCount(); ++row) {
      auto *combo = qobject_cast<QComboBox*>(loads_->cellWidget(row,0));
      if (combo && combo->currentIndex() >= count) {
        message_->setText(tr("Сначала удалите нагрузки с удаляемых стержней."));
        const QSignalBlocker block(rodCount_);
        rodCount_->setValue(old);
        return;
      }
    }
  updating_ = true;
  rods_->setRowCount(count);
  generatedNames_.resize(count);
  originalRodIndices_.resize(count);
  for (int row = old; row < count; ++row) {
    originalRodIndices_[row] = -1;
    generatedNames_[row] = true;
    put(rods_,row,RodHeight,"0.5");
    checkCell(rods_,row,RodHingeStart,false);
    checkCell(rods_,row,RodHingeEnd,false);
    checkCell(rods_,row,RodTemperature,false);
    for (int column : {RodQx, RodQy, RodEa, RodEi, RodTUpper, RodTLower})
      put(rods_,row,column,"0");
    for (int column : {RodHingeStart, RodHingeEnd, RodTemperature})
      connect(qobject_cast<QCheckBox*>(rods_->cellWidget(row,column)), &QCheckBox::toggled,
              this, [this] { refreshPreview(); });
  }
  updateRodSelectors();
  for (int row = old; row < count; ++row) {
    int selectedStart = -1, selectedEnd = -1;
    for (int a = 0; a < points_->rowCount() && selectedStart < 0; ++a)
      for (int b = a+1; b < points_->rowCount(); ++b) {
        bool used = false;
        for (int previous = 0; previous < row; ++previous) {
          const int p = endpoint(previous,1)->currentIndex(), q = endpoint(previous,2)->currentIndex();
          used |= (p == a && q == b) || (p == b && q == a);
        }
        if (!used) { selectedStart = a; selectedEnd = b; break; }
      }
    if (selectedStart < 0) {
      rods_->setRowCount(row);
      generatedNames_.resize(row);
      originalRodIndices_.resize(row);
      const QSignalBlocker block(rodCount_);
      rodCount_->setValue(row);
      message_->setText(tr("Все пары точек уже соединены стержнями."));
      updating_ = false;
      refreshPreview();
      return;
    }
    endpoint(row,1)->setCurrentIndex(selectedStart);
    endpoint(row,2)->setCurrentIndex(selectedEnd);
    updateGeneratedName(row);
  }
  updating_ = false;
  updateLoadSelectors();
  message_->clear();
  refreshPreview();
}
void GeometryEditor::resizeLoads(int count) {
  if (updating_) return;
  if (count > 0 && rods_->rowCount() == 0) {
    message_->setText(tr("Сначала добавьте стержень."));
    const QSignalBlocker block(loadCount_);
    loadCount_->setValue(loads_->rowCount());
    return;
  }
  const int old = loads_->rowCount();
  updating_ = true;
  loads_->setRowCount(count);
  for (int row = old; row < count; ++row)
    for (int column = 1; column < 5; ++column)
      put(loads_, row, column, column == 1 ? "0.5" : "0");
  updateLoadSelectors();
  updating_ = false;
  message_->clear();
  refreshPreview();
}
void GeometryEditor::removeRodRow(int row, bool confirm) {
  if (row < 0 || row >= rods_->rowCount()) return;
  int attachedLoads = 0;
  for (int load = 0; load < loads_->rowCount(); ++load) {
    auto *selector = qobject_cast<QComboBox*>(loads_->cellWidget(load, 0));
    if (selector && selector->currentIndex() == row) ++attachedLoads;
  }
  if (confirm && attachedLoads > 0 && QMessageBox::question(this, tr("Удалить стержень"),
      tr("Вместе со стержнем будут удалены %1 сосредоточенных нагрузок. Продолжить?")
        .arg(attachedLoads)) != QMessageBox::Yes) return;
  const bool wasUpdating = updating_;
  updating_ = true;
  for (int load = loads_->rowCount()-1; load >= 0; --load) {
    auto *selector = qobject_cast<QComboBox*>(loads_->cellWidget(load, 0));
    if (selector && selector->currentIndex() == row) loads_->removeRow(load);
  }
  QVector<int> loadRods;
  for (int load = 0; load < loads_->rowCount(); ++load)
    loadRods.append(qobject_cast<QComboBox*>(loads_->cellWidget(load, 0))->currentIndex());
  rods_->removeRow(row);
  generatedNames_.removeAt(row);
  originalRodIndices_.removeAt(row);
  {
    const QSignalBlocker block(rodCount_);
    rodCount_->setValue(rods_->rowCount());
  }
  {
    const QSignalBlocker block(loadCount_);
    loadCount_->setValue(loads_->rowCount());
  }
  updateLoadSelectors();
  for (int load = 0; load < loads_->rowCount(); ++load)
    qobject_cast<QComboBox*>(loads_->cellWidget(load, 0))->setCurrentIndex(
      loadRods[load] > row ? loadRods[load]-1 : loadRods[load]);
  updating_ = wasUpdating;
  message_->clear();
  refreshPreview();
}
void GeometryEditor::removePointRow(int row) {
  if (row < 0 || row >= points_->rowCount()) return;
  QVector<int> attachedRods;
  for (int rod = 0; rod < rods_->rowCount(); ++rod)
    if (endpoint(rod, 1)->currentIndex() == row || endpoint(rod, 2)->currentIndex() == row)
      attachedRods.append(rod);
  if (!attachedRods.isEmpty() && QMessageBox::question(this, tr("Удалить точку"),
      tr("Вместе с точкой будут удалены %1 примыкающих стержней и их нагрузки. Продолжить?")
        .arg(attachedRods.size())) != QMessageBox::Yes) return;
  for (int index = attachedRods.size()-1; index >= 0; --index)
    removeRodRow(attachedRods[index], false);
  QVector<QPair<int, int>> endpoints;
  for (int rod = 0; rod < rods_->rowCount(); ++rod)
    endpoints.append({endpoint(rod, 1)->currentIndex(), endpoint(rod, 2)->currentIndex()});
  const bool wasUpdating = updating_;
  updating_ = true;
  points_->removeRow(row);
  originalPointIndices_.removeAt(row);
  {
    const QSignalBlocker block(pointCount_);
    pointCount_->setValue(points_->rowCount());
  }
  updateRodSelectors();
  for (int rod = 0; rod < rods_->rowCount(); ++rod) {
    endpoint(rod, 1)->setCurrentIndex(endpoints[rod].first > row
      ? endpoints[rod].first-1 : endpoints[rod].first);
    endpoint(rod, 2)->setCurrentIndex(endpoints[rod].second > row
      ? endpoints[rod].second-1 : endpoints[rod].second);
    updateGeneratedName(rod);
  }
  updating_ = wasUpdating;
  message_->clear();
  refreshPreview();
}
void GeometryEditor::refreshPreview() {
  QVector<QPointF> positions;
  QStringList names, rodNames;
  QVector<QPair<int,int>> edges;
  QVector<mohr::NodeDto> previewNodes;
  QVector<mohr::RodDto> previewRods;
  QVector<mohr::PointLoadDto> previewPointLoads;
  QVector<bool> hingeNodes(points_->rowCount(), false);
  for (int row = 0; row < points_->rowCount(); ++row) {
    double x = 0, y = 0;
    parseNumber(cell(points_,row,1),x);
    parseNumber(cell(points_,row,2),y);
    positions.append(QPointF(x,y));
    names.append(pointName(row));
    mohr::NodeDto node{};
    node.index = row;
    const auto *support = qobject_cast<QComboBox*>(points_->cellWidget(row, PointSupport));
    node.support = support ? support->currentIndex() : 0;
    parseNumber(cell(points_,row,PointNormal),node.normal_deg);
    parseNumber(cell(points_,row,PointFx),node.fx);
    parseNumber(cell(points_,row,PointFy),node.fy);
    parseNumber(cell(points_,row,PointMz),node.mz);
    previewNodes.append(node);
  }
  for (int row = 0; row < rods_->rowCount(); ++row) {
    edges.append({endpoint(row,1)->currentIndex(), endpoint(row,2)->currentIndex()});
    rodNames.append(cell(rods_,row,0));
    mohr::RodDto item{};
    item.hinge_start = qobject_cast<QCheckBox*>(rods_->cellWidget(row,RodHingeStart))->isChecked();
    item.hinge_end = qobject_cast<QCheckBox*>(rods_->cellWidget(row,RodHingeEnd))->isChecked();
    item.has_temperature = qobject_cast<QCheckBox*>(rods_->cellWidget(row,RodTemperature))->isChecked();
    parseNumber(cell(rods_,row,RodTUpper),item.t_upper);
    parseNumber(cell(rods_,row,RodTLower),item.t_lower);
    parseNumber(cell(rods_,row,RodQx),item.qx);
    parseNumber(cell(rods_,row,RodQy),item.qy);
    if (item.hinge_start && edges.last().first >= 0 && edges.last().first < hingeNodes.size())
      hingeNodes[edges.last().first] = true;
    if (item.hinge_end && edges.last().second >= 0 && edges.last().second < hingeNodes.size())
      hingeNodes[edges.last().second] = true;
    previewRods.append(item);
  }
  for (int row = 0; row < loads_->rowCount(); ++row) {
    auto *combo = qobject_cast<QComboBox*>(loads_->cellWidget(row,0));
    mohr::PointLoadDto item{};
    item.rod = combo ? combo->currentIndex() : 0;
    item.index = row;
    parseNumber(cell(loads_,row,1),item.xi);
    parseNumber(cell(loads_,row,2),item.fx);
    parseNumber(cell(loads_,row,3),item.fy);
    parseNumber(cell(loads_,row,4),item.mz);
    previewPointLoads.append(item);
  }
  preview_->beginUpdate();
  preview_->setModel(positions,names,edges,rodNames);
  preview_->setHingeNodes(hingeNodes);
  preview_->setLoads(previewNodes,previewRods);
  preview_->setPointLoads(previewPointLoads);
  preview_->endUpdate();
  preview_->resetView();
}
void GeometryEditor::accept() {
  if (points_->rowCount() < originalPointCount_ || rods_->rowCount() < originalRodCount_
      || loads_->rowCount() < originalLoadCount_) {
    if (QMessageBox::question(this, tr("Удалить строки"),
      tr("Удаляемые точки, стержни и связанные с ними расчётные данные будут удалены. Продолжить?"))
        != QMessageBox::Yes) return;
  }
  rust::Vec<mohr::GeometryNodeDto> nodes;
  rust::Vec<mohr::GeometryRodDto> rods;
  rust::Vec<mohr::GeometryPointLoadDto> pointLoads;
  for (int row = 0; row < points_->rowCount(); ++row) {
    double x = 0, y = 0;
    if (!parseNumber(cell(points_,row,1),x) || !parseNumber(cell(points_,row,2),y)) {
      message_->setText(tr("Точка, строка %1: координаты должны быть конечными числами.").arg(row+1));
      return;
    }
    mohr::GeometryNodeDto item;
    item.source_index = originalPointIndices_[row];
    item.id = utf8(pointName(row)); item.x = x; item.y = y;
    const auto *support = qobject_cast<QComboBox*>(points_->cellWidget(row, PointSupport));
    item.support = support ? support->currentIndex() : 0;
    if (!parseNumber(cell(points_,row,PointNormal),item.normal_deg) ||
        !parseNumber(cell(points_,row,PointFx),item.fx) ||
        !parseNumber(cell(points_,row,PointFy),item.fy) ||
        !parseNumber(cell(points_,row,PointMz),item.mz)) {
      message_->setText(tr("Точка, строка %1: параметры опоры и нагрузки должны быть конечными числами.").arg(row+1));
      return;
    }
    nodes.push_back(std::move(item));
  }
  for (int row = 0; row < rods_->rowCount(); ++row) {
    double h = 0;
    if (!parseNumber(cell(rods_,row,RodHeight),h)) {
      message_->setText(tr("Стержень, строка %1: h должно быть конечным числом.").arg(row+1));
      return;
    }
    mohr::GeometryRodDto item;
    item.source_index = originalRodIndices_[row];
    item.id = utf8(cell(rods_,row,0));
    item.start = endpoint(row,1)->currentIndex();
    item.end = endpoint(row,2)->currentIndex();
    item.h = h;
    item.hinge_start = qobject_cast<QCheckBox*>(rods_->cellWidget(row,RodHingeStart))->isChecked();
    item.hinge_end = qobject_cast<QCheckBox*>(rods_->cellWidget(row,RodHingeEnd))->isChecked();
    item.has_temperature = qobject_cast<QCheckBox*>(rods_->cellWidget(row,RodTemperature))->isChecked();
    if (!parseNumber(cell(rods_,row,RodQx),item.qx) ||
        !parseNumber(cell(rods_,row,RodQy),item.qy) ||
        !parseNumber(cell(rods_,row,RodEa),item.ea) ||
        !parseNumber(cell(rods_,row,RodEi),item.ei) ||
        !parseNumber(cell(rods_,row,RodTUpper),item.t_upper) ||
        !parseNumber(cell(rods_,row,RodTLower),item.t_lower)) {
      message_->setText(tr("Стержень, строка %1: нагрузки, температуры и жёсткости должны быть конечными числами.").arg(row+1));
      return;
    }
    rods.push_back(std::move(item));
  }
  for (int row = 0; row < loads_->rowCount(); ++row) {
    auto *combo = qobject_cast<QComboBox*>(loads_->cellWidget(row,0));
    mohr::GeometryPointLoadDto item;
    item.rod = combo ? combo->currentIndex() : 0;
    if (!parseNumber(cell(loads_,row,1),item.xi) ||
        !parseNumber(cell(loads_,row,2),item.fx) ||
        !parseNumber(cell(loads_,row,3),item.fy) ||
        !parseNumber(cell(loads_,row,4),item.mz) || item.xi < 0 || item.xi > 1) {
      message_->setText(tr("Нагрузка, строка %1: x/L должно быть от 0 до 1, силы и момент — конечными числами.").arg(row+1));
      return;
    }
    pointLoads.push_back(std::move(item));
  }
  try {
    mohr::document_replace_geometry(document_, std::move(nodes), std::move(rods),
                                    std::move(pointLoads));
    QDialog::accept();
  } catch (const std::exception &error) {
    message_->setText(QString::fromUtf8(error.what()));
  }
}
