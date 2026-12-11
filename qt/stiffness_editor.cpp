#include "stiffness_editor.h"

#include <QCheckBox>
#include <QComboBox>
#include <QDialogButtonBox>
#include <QDoubleSpinBox>
#include <QEvent>
#include <QHBoxLayout>
#include <QHeaderView>
#include <QLabel>
#include <QLineEdit>
#include <QMessageBox>
#include <QPushButton>
#include <QSpinBox>
#include <QStackedWidget>
#include <QTableWidget>
#include <QTimer>
#include <QVBoxLayout>

#include <algorithm>
#include <cmath>
#include <cstdint>

namespace {
QString qs(const rust::String &text) {
  return QString::fromUtf8(text.data(), static_cast<qsizetype>(text.size()));
}

std::string utf8(const QString &text) {
  const QByteArray bytes = text.toUtf8();
  return std::string(bytes.constData(), static_cast<size_t>(bytes.size()));
}

class NumberInput final : public QDoubleSpinBox {
public:
  explicit NumberInput(double value, bool positive = false) {
    setRange(positive ? 0.0 : -1e15, 1e15);
    setDecimals(10);
    setValue(value);
    setKeyboardTracking(false);
    lineEdit()->installEventFilter(this);
  }

protected:
  QString textFromValue(double value) const override {
    return locale().toString(value, 'g', 12);
  }
  bool eventFilter(QObject *watched, QEvent *event) override {
    if (watched == lineEdit() && event->type() == QEvent::MouseButtonRelease)
      QTimer::singleShot(0, this, [this] { lineEdit()->selectAll(); });
    return QDoubleSpinBox::eventFilter(watched, event);
  }
};

QTableWidgetItem *item(const QString &text, bool editable = true) {
  auto *result = new QTableWidgetItem(text);
  if (!editable) result->setFlags(result->flags() & ~Qt::ItemIsEditable);
  return result;
}

QComboBox *assignment(QTableWidget *table, int row, int column) {
  return qobject_cast<QComboBox *>(table->cellWidget(row, column));
}

QCheckBox *numericCheck(QTableWidget *table, int row, int column) {
  return table->cellWidget(row, column)->findChild<QCheckBox *>("numeric");
}

QCheckBox *analyticalCheck(QTableWidget *table, int row) {
  return table->cellWidget(row, 5)->findChild<QCheckBox *>("analytical");
}

QStackedWidget *geometryStack(QTableWidget *table, int row, int column) {
  return qobject_cast<QStackedWidget *>(table->cellWidget(row, column));
}

QStackedWidget *valueStack(QTableWidget *table, int row) {
  return qobject_cast<QStackedWidget *>(table->cellWidget(row, 2));
}

QStackedWidget *makeValue(bool numeric, double factor, double mantissa, int exponent,
                          const QString &symbol, bool positive) {
  auto *stack = new QStackedWidget;
  auto *symbolic = new QWidget;
  auto *symbolicLayout = new QHBoxLayout(symbolic);
  symbolicLayout->setContentsMargins(3, 1, 3, 1);
  auto *factorInput = new NumberInput(factor, positive);
  factorInput->setObjectName("factor");
  symbolicLayout->addWidget(factorInput, 1);
  symbolicLayout->addWidget(new QLabel(symbol));
  stack->addWidget(symbolic);

  auto *direct = new QWidget;
  auto *directLayout = new QHBoxLayout(direct);
  directLayout->setContentsMargins(3, 1, 3, 1);
  auto *mantissaInput = new NumberInput(mantissa, positive);
  mantissaInput->setObjectName("mantissa");
  directLayout->addWidget(mantissaInput, 1);
  directLayout->addWidget(new QLabel(QString::fromUtf8("× 10^")));
  auto *power = new QSpinBox;
  power->setObjectName("exponent");
  power->setRange(-30, 30);
  power->setValue(exponent);
  power->setFixedWidth(65);
  directLayout->addWidget(power);
  stack->addWidget(direct);
  stack->setCurrentIndex(numeric ? 1 : 0);
  return stack;
}

QStackedWidget *makeGeometryValue(bool analytical, double value, double numericDefault,
                                      const QString &symbol) {
  auto *stack = new QStackedWidget;
  auto *direct = new NumberInput(analytical ? numericDefault : value, true);
  direct->setObjectName("numericValue");
  stack->addWidget(direct);
  auto *symbolic = new QWidget;
  auto *layout = new QHBoxLayout(symbolic);
  layout->setContentsMargins(3, 1, 3, 1);
  auto *factor = new NumberInput(analytical ? value : 1.0, true);
  factor->setObjectName("factorValue");
  layout->addWidget(factor, 1);
  layout->addWidget(new QLabel(symbol));
  stack->addWidget(symbolic);
  stack->setCurrentIndex(analytical ? 1 : 0);
  return stack;
}

QWidget *makeAnalyticalCheck(QStackedWidget *e, QStackedWidget *a, QStackedWidget *i,
                             bool analytical) {
  auto *container = new QWidget;
  auto *layout = new QHBoxLayout(container);
  layout->setContentsMargins(3, 0, 3, 0);
  auto *check = new QCheckBox;
  check->setObjectName("analytical");
  check->setChecked(analytical);
  layout->addWidget(check, 0, Qt::AlignCenter);
  QObject::connect(check, &QCheckBox::toggled, container, [e, a, i](bool enabled) {
    e->setCurrentIndex(enabled ? 0 : 1);
    a->setCurrentIndex(enabled ? 1 : 0);
    i->setCurrentIndex(enabled ? 1 : 0);
  });
  return container;
}

QWidget *makeCheck(QStackedWidget *stack, bool numeric) {
  auto *container = new QWidget;
  auto *layout = new QHBoxLayout(container);
  layout->setContentsMargins(3, 0, 3, 0);
  auto *check = new QCheckBox;
  check->setObjectName("numeric");
  check->setChecked(numeric);
  layout->addWidget(check, 0, Qt::AlignCenter);
  QObject::connect(check, &QCheckBox::toggled, stack, [stack](bool enabled) {
    stack->setCurrentIndex(enabled ? 1 : 0);
    if (enabled) {
      auto *input = stack->findChild<QDoubleSpinBox *>("mantissa");
      input->setFocus();
      input->selectAll();
    }
  });
  return container;
}

QString compact(double value) { return QString::number(value, 'g', 11); }
} // namespace

StiffnessEditor::StiffnessEditor(mohr::Document &document, Mode mode, QWidget *parent)
    : QDialog(parent), document_(document), mode_(mode) {
  setWindowTitle(mode == Mode::Stiffness ? tr("Наборы жёсткости E, A, I")
                 : mode == Mode::Thermal ? tr("Коэффициенты α")
                                         : tr("Назначение свойств стержням"));
  resize(mode == Mode::Assignments ? 1050 : 930, 600);
  setMinimumSize(720, 420);
  auto *root = new QVBoxLayout(this);
  auto *hint = new QLabel;
  hint->setWordWrap(true);
  if (mode == Mode::Stiffness) {
    hint->setText(tr("Без галочки задаются численные E, A, I. С галочкой вводятся только коэффициенты при E₀, A₀, I₀; численные значения скрыты и не используются. Для МКЭ статически неопределимой рамы нужны численные жёсткости."));
  } else if (mode == Mode::Thermal) {
    hint->setText(tr("Без галочки указывается коэффициент при общем α; с галочкой — численное α в виде мантиссы × 10ⁿ. Назначение стержням выполняется в отдельной таблице."));
  } else {
    hint->setText(tr("Каждому стержню можно назначить набор E, A, I и коэффициент α. «Прежний ввод» сохраняет старые EI/EA без изменения расчёта. Итоговые EA и EI показаны справа."));
  }
  root->addWidget(hint);

  if (mode != Mode::Assignments) {
    auto *countLine = new QHBoxLayout;
    countLine->addWidget(new QLabel(tr("Количество наборов:")));
    count_ = new QSpinBox;
    count_->setRange(0, 100);
    countLine->addWidget(count_);
    countLine->addStretch();
    root->addLayout(countLine);
  }

  table_ = new QTableWidget;
  table_->verticalHeader()->setVisible(false);
  table_->setAlternatingRowColors(true);
  table_->setSelectionBehavior(QAbstractItemView::SelectRows);
  if (mode == Mode::Stiffness) {
    table_->setColumnCount(6);
    table_->setHorizontalHeaderLabels({tr("№"), tr("Имя"), "E", "A", "I",
                                       tr("Задано аналитически")});
    for (const auto &preset : mohr::document_stiffness_presets(document_))
      addStiffnessRow(preset);
    if (!table_->rowCount()) {
      mohr::StiffnessPresetDto preset;
      preset.id = 1;
      preset.name = utf8(tr("Жёсткость 1"));
      preset.numeric = true;
      preset.factor = 1.0;
      preset.mantissa = 12.0;
      preset.exponent = 3;
      preset.area = 1600.0;
      preset.inertia = 213333.33;
      preset.all_analytical = false;
      addStiffnessRow(preset);
    }
  } else if (mode == Mode::Thermal) {
    table_->setColumnCount(4);
    table_->setHorizontalHeaderLabels({tr("№"), tr("Имя"), "α",
                                       tr("Задано численно")});
    for (const auto &preset : mohr::document_properties(document_, true))
      addThermalRow(preset);
    if (!table_->rowCount()) {
      mohr::PropertyDto preset;
      preset.id = 1;
      preset.name = utf8(tr("Расширение 1"));
      preset.numeric = false;
      preset.factor = preset.mantissa = 1.0;
      preset.exponent = -5;
      addThermalRow(preset);
    }
  } else {
    table_->setColumnCount(4);
    table_->setHorizontalHeaderLabels({tr("Стержень"), tr("Набор E, A, I"),
                                       tr("Коэффициент α"), tr("Расчётные EA и EI")});
    const auto rods = mohr::document_rods(document_);
    const auto stiffness = mohr::document_stiffness_presets(document_);
    const auto thermal = mohr::document_properties(document_, true);
    table_->setRowCount(static_cast<int>(rods.size()));
    for (int row = 0; row < static_cast<int>(rods.size()); ++row) {
      table_->setItem(row, 0, item(qs(rods[row].id), false));
      auto *stiffnessBox = new QComboBox;
      stiffnessBox->addItem(tr("Прежний ввод EI/EA"), -1);
      for (const auto &preset : stiffness)
        stiffnessBox->addItem(qs(preset.name), static_cast<int>(preset.id));
      stiffnessBox->setCurrentIndex(std::max(0, stiffnessBox->findData(rods[row].stiffness_preset)));
      table_->setCellWidget(row, 1, stiffnessBox);
      originalStiffnessIds_.append(rods[row].stiffness_preset);

      auto *thermalBox = new QComboBox;
      thermalBox->addItem(tr("Без назначения"), -1);
      for (const auto &preset : thermal)
        thermalBox->addItem(qs(preset.name), static_cast<int>(preset.id));
      thermalBox->setCurrentIndex(std::max(0, thermalBox->findData(rods[row].alpha_preset)));
      table_->setCellWidget(row, 2, thermalBox);
      table_->setItem(row, 3, item(QString(), false));
      connect(stiffnessBox, &QComboBox::currentIndexChanged, this,
              [this, row] { refreshEffective(row); });
      refreshEffective(row);
    }
  }
  table_->horizontalHeader()->setSectionResizeMode(0, QHeaderView::ResizeToContents);
  table_->horizontalHeader()->setSectionResizeMode(1, QHeaderView::Stretch);
  for (int column = 2; column < table_->columnCount(); ++column)
    table_->horizontalHeader()->setSectionResizeMode(column, QHeaderView::Stretch);
  if (mode != Mode::Assignments) {
    table_->horizontalHeader()->setSectionResizeMode(table_->columnCount() - 1,
                                                      QHeaderView::ResizeToContents);
    count_->setValue(table_->rowCount());
    connect(count_, qOverload<int>(&QSpinBox::valueChanged), this,
            [this](int value) { setCount(value); });
  }
  root->addWidget(table_, 1);
  auto *buttons = new QDialogButtonBox(QDialogButtonBox::Ok | QDialogButtonBox::Cancel);
  buttons->button(QDialogButtonBox::Ok)->setText(tr("Применить"));
  buttons->button(QDialogButtonBox::Cancel)->setText(tr("Отмена"));
  connect(buttons, &QDialogButtonBox::accepted, this, &StiffnessEditor::accept);
  connect(buttons, &QDialogButtonBox::rejected, this, &StiffnessEditor::reject);
  root->addWidget(buttons);
}

void StiffnessEditor::addStiffnessRow(const mohr::StiffnessPresetDto &preset) {
  const int row = table_->rowCount();
  table_->insertRow(row);
  table_->setRowHeight(row, 46);
  table_->setItem(row, 0, item(QString::number(preset.id), false));
  table_->setItem(row, 1, item(qs(preset.name)));
  auto *e = makeValue(preset.numeric, preset.factor,
                      preset.all_analytical ? 12.0 : preset.mantissa,
                      preset.all_analytical ? 3 : preset.exponent, tr("· E₀"), true);
  auto *a = makeGeometryValue(preset.all_analytical, preset.area, 1600.0, tr("· A₀"));
  auto *i = makeGeometryValue(preset.all_analytical, preset.inertia, 213333.33, tr("· I₀"));
  table_->setCellWidget(row, 2, e);
  table_->setCellWidget(row, 3, a);
  table_->setCellWidget(row, 4, i);
  table_->setCellWidget(row, 5, makeAnalyticalCheck(e, a, i, preset.all_analytical));
}

void StiffnessEditor::addThermalRow(const mohr::PropertyDto &preset) {
  const int row = table_->rowCount();
  table_->insertRow(row);
  table_->setRowHeight(row, 46);
  table_->setItem(row, 0, item(QString::number(preset.id), false));
  table_->setItem(row, 1, item(qs(preset.name)));
  auto *stack = makeValue(preset.numeric, preset.factor, preset.mantissa, preset.exponent,
                          tr("· α"), false);
  table_->setCellWidget(row, 2, stack);
  table_->setCellWidget(row, 3, makeCheck(stack, preset.numeric));
}

void StiffnessEditor::setCount(int count) {
  while (table_->rowCount() > count)
    table_->removeRow(table_->rowCount() - 1);
  while (table_->rowCount() < count) {
    unsigned next = 1;
    for (int row = 0; row < table_->rowCount(); ++row)
      next = std::max(next, table_->item(row, 0)->text().toUInt() + 1);
    if (mode_ == Mode::Stiffness) {
      mohr::StiffnessPresetDto preset;
      preset.id = next;
      preset.name = utf8(tr("Жёсткость %1").arg(next));
      preset.numeric = true;
      preset.factor = 1.0;
      preset.mantissa = 12.0;
      preset.exponent = 3;
      preset.area = 1600.0;
      preset.inertia = 213333.33;
      preset.all_analytical = false;
      addStiffnessRow(preset);
    } else {
      mohr::PropertyDto preset;
      preset.id = next;
      preset.name = utf8(tr("Расширение %1").arg(next));
      preset.numeric = false;
      preset.factor = preset.mantissa = 1.0;
      preset.exponent = -5;
      addThermalRow(preset);
    }
  }
}

void StiffnessEditor::refreshEffective(int row) {
  const int id = assignment(table_, row, 1)->currentData().toInt();
  QString text;
  if (id < 0) {
    text = originalStiffnessIds_[row] < 0
             ? qs(mohr::document_member_stiffness_display(document_, row))
             : tr("Прежние EA/EI после применения");
  } else {
    for (const auto &preset : mohr::document_stiffness_presets(document_)) {
      if (static_cast<int>(preset.id) != id) continue;
      if (preset.all_analytical) {
        text = tr("EA=%1·E₀A₀; EI=%2·E₀I₀")
                   .arg(compact(preset.factor * preset.area),
                        compact(preset.factor * preset.inertia));
      } else if (preset.numeric) {
        const double e = preset.mantissa * std::pow(10.0, preset.exponent);
        text = tr("EA=%1; EI МКЭ=%2; EI МС=%3")
                   .arg(compact(e * preset.area),
                        compact(e * preset.inertia * 1.0e-4),
                        compact(e * preset.inertia));
      } else {
        text = tr("EA=%1·E₀; EI=%2·E₀").arg(compact(preset.factor * preset.area),
                                               compact(preset.factor * preset.inertia));
      }
      break;
    }
  }
  table_->item(row, 3)->setText(text);
}

void StiffnessEditor::accept() {
  try {
    if (mode_ == Mode::Stiffness) {
      rust::Vec<mohr::StiffnessPresetDto> presets;
      for (int row = 0; row < table_->rowCount(); ++row) {
        mohr::StiffnessPresetDto preset;
        preset.id = table_->item(row, 0)->text().toUInt();
        QString name = table_->item(row, 1)->text().trimmed();
        if (name.isEmpty()) name = tr("Жёсткость %1").arg(preset.id);
        preset.name = utf8(name);
        const auto *stack = valueStack(table_, row);
        preset.all_analytical = analyticalCheck(table_, row)->isChecked();
        preset.numeric = stack->currentIndex() == 1;
        preset.factor = stack->findChild<QDoubleSpinBox *>("factor")->value();
        preset.mantissa = preset.all_analytical ? 0.0 : stack->findChild<QDoubleSpinBox *>("mantissa")->value();
        preset.exponent = preset.all_analytical ? 0 : stack->findChild<QSpinBox *>("exponent")->value();
        auto *a = geometryStack(table_, row, 3);
        auto *i = geometryStack(table_, row, 4);
        preset.area = a->findChild<QDoubleSpinBox *>(preset.all_analytical ? "factorValue" : "numericValue")->value();
        preset.inertia = i->findChild<QDoubleSpinBox *>(preset.all_analytical ? "factorValue" : "numericValue")->value();
        presets.push_back(std::move(preset));
      }
      mohr::document_replace_stiffness_presets(document_, std::move(presets));
    } else if (mode_ == Mode::Thermal) {
      rust::Vec<mohr::PropertyDto> presets;
      for (int row = 0; row < table_->rowCount(); ++row) {
        mohr::PropertyDto preset;
        preset.id = table_->item(row, 0)->text().toUInt();
        QString name = table_->item(row, 1)->text().trimmed();
        if (name.isEmpty()) name = tr("Расширение %1").arg(preset.id);
        preset.name = utf8(name);
        const auto *stack = valueStack(table_, row);
        preset.numeric = numericCheck(table_, row, 3)->isChecked();
        preset.factor = stack->findChild<QDoubleSpinBox *>("factor")->value();
        preset.mantissa = stack->findChild<QDoubleSpinBox *>("mantissa")->value();
        preset.exponent = stack->findChild<QSpinBox *>("exponent")->value();
        presets.push_back(std::move(preset));
      }
      mohr::document_replace_thermal_presets(document_, std::move(presets));
    } else {
      rust::Vec<std::int32_t> stiffness, thermal;
      for (int row = 0; row < table_->rowCount(); ++row) {
        stiffness.push_back(assignment(table_, row, 1)->currentData().toInt());
        thermal.push_back(assignment(table_, row, 2)->currentData().toInt());
      }
      mohr::document_assign_stiffness_and_alpha(document_, std::move(stiffness),
                                                 std::move(thermal));
    }
    QDialog::accept();
  } catch (const std::exception &error) {
    QMessageBox::warning(this, tr("Ошибка свойств"), QString::fromUtf8(error.what()));
  }
}
