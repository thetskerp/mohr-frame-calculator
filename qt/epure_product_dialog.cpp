#include "epure_product_dialog.h"

#include "mohr-frame/src/bridge.rs.h"

#include <QComboBox>
#include <QDialogButtonBox>
#include <QDoubleSpinBox>
#include <QEvent>
#include <QFormLayout>
#include <QGroupBox>
#include <QHBoxLayout>
#include <QLabel>
#include <QLineEdit>
#include <QPainter>
#include <QPaintEvent>
#include <QPalette>
#include <QPlainTextEdit>
#include <QPolygonF>
#include <QPushButton>
#include <QSizePolicy>
#include <QTimer>
#include <QVBoxLayout>

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <utility>

class EpureProductPlot final : public QWidget {
public:
  explicit EpureProductPlot(QWidget *parent = nullptr) : QWidget(parent) {
    setMinimumHeight(260);
    setSizePolicy(QSizePolicy::Expanding, QSizePolicy::Expanding);
  }

  void setCurves(QVector<QPointF> first, QVector<QPointF> second, double length) {
    first_ = std::move(first);
    second_ = std::move(second);
    length_ = length;
    update();
  }

protected:
  void paintEvent(QPaintEvent *) override {
    QPainter painter(this);
    painter.setRenderHint(QPainter::Antialiasing);
    const QColor text = palette().color(QPalette::WindowText);
    const QColor base = palette().color(QPalette::Base);
    const QColor grid = text.darker(150);
    painter.fillRect(rect(), base);

    const double left = 64.0, right = width() - 24.0;
    if (right <= left || height() < 120) return;
    const double rowHeight = (height() - 34.0) / 2.0;
    const QColor colors[2] = {QColor("#2f83da"), QColor("#df7048")};
    const QVector<QPointF> *curves[2] = {&first_, &second_};
    for (int row = 0; row < 2; ++row) {
      const double top = 10.0 + row * rowHeight;
      const double bottom = top + rowHeight - 8.0;
      const double middle = (top + bottom) / 2.0;
      const double amplitude = (bottom - top) * 0.39;
      painter.setPen(QPen(grid, 1, Qt::DashLine));
      painter.drawLine(QPointF(left, middle), QPointF(right, middle));
      painter.setPen(text);
      painter.drawText(QRectF(8, top, left - 12, 25),
                       Qt::AlignLeft | Qt::AlignVCenter,
                       row == 0 ? tr("Эпюра 1") : tr("Эпюра 2"));
      const auto &curve = *curves[row];
      if (curve.isEmpty()) continue;
      double maxAbs = 0.0;
      for (const QPointF &point : curve)
        maxAbs = std::max(maxAbs, std::abs(point.y()));
      if (maxAbs <= 0.0) maxAbs = 1.0;
      QPolygonF path;
      path.reserve(curve.size());
      for (const QPointF &point : curve)
        path << QPointF(left + point.x() * (right - left),
                        middle - point.y() / maxAbs * amplitude);
      painter.setPen(QPen(colors[row], 2.5));
      painter.drawPolyline(path);
      painter.setBrush(colors[row]);
      const int last = static_cast<int>(curve.size()) - 1;
      const int sampleIndices[3] = {0, last / 2, last};
      for (int position = 0; position < 3; ++position) {
        const int index = sampleIndices[position];
        const QPointF mark = path[index];
        painter.drawEllipse(mark, 3.0, 3.0);
        constexpr double labelWidth = 105.0, labelHeight = 19.0;
        const double labelX = position == 0 ? left + 4.0
                            : position == 1 ? mark.x() - labelWidth / 2.0
                                            : right - labelWidth - 4.0;
        double labelY = mark.y() - labelHeight - 7.0;
        if (labelY < top + 2.0) labelY = mark.y() + 7.0;
        if (labelY + labelHeight > bottom - 2.0)
          labelY = mark.y() - labelHeight - 7.0;
        const QRectF labelRect(labelX, labelY, labelWidth, labelHeight);
        painter.fillRect(labelRect, base);
        painter.setPen(colors[row]);
        painter.drawText(labelRect,
                         (position == 0 ? Qt::AlignLeft : position == 1 ? Qt::AlignHCenter
                                                                      : Qt::AlignRight) | Qt::AlignVCenter,
                         QString::number(curve[index].y(), 'g', 10));
        painter.setPen(QPen(colors[row], 2.5));
      }
    }
    painter.setPen(text);
    painter.drawText(QRectF(left - 8, height() - 25, 100, 20), Qt::AlignLeft, "x = 0");
    painter.drawText(QRectF((left + right) / 2.0 - 65, height() - 25, 130, 20),
                     Qt::AlignHCenter,
                     QString("x = %1").arg(QString::number(length_ / 2.0, 'g', 10)));
    painter.drawText(QRectF(right - 115, height() - 25, 115, 20), Qt::AlignRight,
                     QString("x = %1").arg(QString::number(length_, 'g', 10)));
  }

private:
  QVector<QPointF> first_;
  QVector<QPointF> second_;
  double length_ = 1.0;
};

namespace {
class SelectAllDoubleSpinBox final : public QDoubleSpinBox {
public:
  SelectAllDoubleSpinBox() { lineEdit()->installEventFilter(this); }

protected:
  bool eventFilter(QObject *watched, QEvent *event) override {
    if (watched == lineEdit() && event->type() == QEvent::MouseButtonRelease)
      QTimer::singleShot(0, this, [this] { lineEdit()->selectAll(); });
    return QDoubleSpinBox::eventFilter(watched, event);
  }
};

QDoubleSpinBox *number(double value, bool positive = false) {
  auto *input = new SelectAllDoubleSpinBox;
  input->setDecimals(6);
  input->setRange(positive ? 0.000001 : -1.0e9, 1.0e9);
  input->setValue(value);
  input->setKeyboardTracking(false);
  input->setSingleStep(0.1);
  return input;
}

QString display(double value) {
  return value == 0.0 ? QString("0") : QString::number(value, 'g', 12);
}

template <typename Inputs>
mohr::DiagramDto diagram(const Inputs &input) {
  mohr::DiagramDto result;
  result.kind = static_cast<std::uint8_t>(input.kind->currentIndex());
  result.left = input.left->value();
  result.right = result.kind == 0 ? result.left : input.right->value();
  result.q_signed = result.kind == 2 ? input.q->value() : 0.0;
  result.extremum = false;
  return result;
}
} // namespace

EpureProductDialog::EpureProductDialog(QWidget *parent) : QDialog(parent) {
  setWindowTitle(tr("Перемножение эпюр"));
  resize(850, 700);
  auto *layout = new QVBoxLayout(this);
  auto *note = new QLabel(tr("Две эпюры на одном стержне. Положительные ординаты отложены вверх; знак q задаёт отклонение параболы от хорды."));
  note->setWordWrap(true);
  layout->addWidget(note);

  auto *lengthRow = new QHBoxLayout;
  lengthRow->addWidget(new QLabel(tr("Длина стержня L:")));
  length_ = number(1.0, true);
  lengthRow->addWidget(length_);
  lengthRow->addStretch();
  layout->addLayout(lengthRow);

  auto makeGroup = [this](const QString &title, Inputs &input) {
    auto *box = new QGroupBox(title);
    auto *form = new QFormLayout(box);
    input.kind = new QComboBox;
    input.kind->addItems({tr("Константа"), tr("Линейная"), tr("Параболическая")});
    input.kind->setCurrentIndex(1);
    input.left = number(0.0);
    input.right = number(0.0);
    input.q = number(0.0);
    input.qLabel = new QLabel(tr("q со знаком:"));
    input.middle = new QLabel;
    form->addRow(tr("Вид эпюры:"), input.kind);
    form->addRow(tr("Ордината при x = 0:"), input.left);
    form->addRow(tr("Ордината при x = L:"), input.right);
    form->addRow(input.qLabel, input.q);
    form->addRow(tr("Ордината при x = L/2:"), input.middle);
    updateInputVisibility(input);
    auto *saved = &input;
    connect(input.kind, &QComboBox::currentIndexChanged, this, [this, saved] {
      updateInputVisibility(*saved);
      recalculate(false);
    });
    for (auto *field : {input.left, input.right, input.q})
      connect(field, &QDoubleSpinBox::valueChanged, this,
              [this] { recalculate(false); });
    return box;
  };
  auto *groups = new QHBoxLayout;
  groups->addWidget(makeGroup(tr("Эпюра 1"), first_));
  groups->addWidget(makeGroup(tr("Эпюра 2"), second_));
  layout->addLayout(groups);
  connect(length_, &QDoubleSpinBox::valueChanged, this,
          [this] { recalculate(false); });

  plot_ = new EpureProductPlot;
  layout->addWidget(plot_, 1);
  result_ = new QPlainTextEdit;
  result_->setReadOnly(true);
  result_->setMinimumHeight(130);
  result_->setPlaceholderText(tr("Нажмите «Перемножить», чтобы увидеть подстановку и результат."));
  layout->addWidget(result_);
  auto *buttons = new QDialogButtonBox(QDialogButtonBox::Close);
  auto *multiply = buttons->addButton(tr("Перемножить"), QDialogButtonBox::ActionRole);
  connect(multiply, &QPushButton::clicked, this, [this] { recalculate(true); });
  connect(buttons, &QDialogButtonBox::rejected, this, &QDialog::reject);
  layout->addWidget(buttons);
  recalculate(false);
}

void EpureProductDialog::updateInputVisibility(Inputs &input) {
  const bool constant = input.kind->currentIndex() == 0;
  if (constant) input.right->setValue(input.left->value());
  input.right->setEnabled(!constant);
  const bool parabola = input.kind->currentIndex() == 2;
  input.q->setVisible(parabola);
  input.qLabel->setVisible(parabola);
}

void EpureProductDialog::recalculate(bool showFormula) {
  if (!length_ || !first_.kind || !second_.kind || !plot_ || !result_) return;
  if (first_.kind->currentIndex() == 0) first_.right->setValue(first_.left->value());
  if (second_.kind->currentIndex() == 0) second_.right->setValue(second_.left->value());
  const auto a = diagram(first_);
  const auto b = diagram(second_);
  try {
    const auto product = mohr::multiply_epure_pair(length_->value(), a, b);
    first_.middle->setText(display(product.first_middle));
    second_.middle->setText(display(product.second_middle));
    QVector<QPointF> first, second;
    first.reserve(product.samples.size());
    second.reserve(product.samples.size());
    for (const auto &sample : product.samples) {
      first.append(QPointF(sample.t, sample.first));
      second.append(QPointF(sample.t, sample.second));
    }
    plot_->setCurves(std::move(first), std::move(second), length_->value());
    if (!showFormula) {
      result_->clear();
      return;
    }
    const QString a0 = display(product.first_left), am = display(product.first_middle);
    const QString a1 = display(product.first_right), b0 = display(product.second_left);
    const QString bm = display(product.second_middle), b1 = display(product.second_right);
    const QString L = display(length_->value());
    QString lines = tr("Ординаты эпюры 1 (0; L/2; L): %1; %2; %3\n"
                       "Ординаты эпюры 2 (0; L/2; L): %4; %5; %6\n")
                        .arg(a0, am, a1, b0, bm, b1);
    if (product.method == 1) {
      const bool approximate = a.kind == 2 && b.kind == 2;
      const QString equality = approximate ? QString::fromUtf8("≈") : QString("=");
      lines += tr("Формула Симпсона (3 точки):\n"
                  "I %1 L/6 · [a₀b₀ + 4aₘbₘ + aₗbₗ]\n"
                  "I %1 %2/6 · [%3·%4 + 4·%5·%6 + %7·%8]")
                   .arg(equality, L, a0, b0, am, bm, a1, b1);
      if (approximate)
        lines += tr("\nДля двух парабол формула Симпсона даёт приближённое значение.");
      lines += tr("\nРезультат: I %1 %2").arg(equality, display(product.integral));
    } else {
      lines += tr("Формула перемножения трапеций:\n"
                  "I = L/6 · [a₀(2b₀+bₗ) + aₗ(b₀+2bₗ)]\n"
                  "I = %1/6 · [%2·(2·%3+%4) + %5·(%3+2·%4)]")
                   .arg(L, a0, b0, b1, a1);
      lines += tr("\nРезультат: I = %1").arg(display(product.integral));
    }
    result_->setPlainText(lines);
  } catch (const std::exception &error) {
    plot_->setCurves({}, {}, length_->value());
    first_.middle->setText("—");
    second_.middle->setText("—");
    result_->setPlainText(QString::fromUtf8(error.what()));
  }
}
